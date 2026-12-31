//! Real loopback sockets. The local certificate is trusted only by the test client.
use super::*;
use rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig, ServerConnection};
use std::net::TcpListener;

#[test]
fn system_resolution_limits_cancel_and_reap_hung_helpers() {
    use super::super::stage::{powershell, wait_child};
    for (alive, timeout) in [(false, IO_TIMEOUT), (true, Duration::ZERO)] {
        let mut child = powershell("[Threading.Thread]::Sleep(30000)")
            .unwrap()
            .spawn()
            .unwrap();
        assert!(wait_child(&mut child, &AtomicBool::new(alive), timeout).is_err());
        assert!(child.try_wait().unwrap().is_some());
    }
}

#[test]
fn dual_stack_fallback_and_cancellation_use_only_resolved_addresses() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let candidates = ["[::1]:0".parse().unwrap(), address];
    let active = AtomicBool::new(true);
    let client = dial_addresses(&candidates, &active).unwrap();
    assert_eq!(client.peer_addr().unwrap(), address);
    active.store(false, Ordering::Release);
    assert!(dial_addresses(&candidates, &active).is_err());
}

#[test]
fn closing_preferences_during_connect_rejects_even_a_successful_proxy_reply() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = ProxySettings {
        mode: ProxyMode::Custom,
        protocol: ProxyProtocol::Http,
        address: listener.local_addr().unwrap().to_string(),
    };
    let tls = tls_config().unwrap();
    let alive = Arc::new(AtomicBool::new(true));
    let close = alive.clone();
    let peer = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        let header = read_http_head(&mut socket).unwrap();
        assert!(header.starts_with("CONNECT api.github.com:443 HTTP/1.1"));
        close.store(false, Ordering::Release);
        // The client may have already observed cancellation and closed its end.
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
    });
    let outcome = connect_tcp("api.github.com", 443, &proxy, &alive, &tls);
    peer.join().unwrap();
    assert!(!alive.load(Ordering::Acquire));
    assert!(outcome
        .err()
        .is_some_and(|e| e.contains("Update cancelled")));
}

#[test]
fn loopback_http_https_and_socks5_tunnels_require_exact_success_replies() {
    let rcgen::CertifiedKey { cert, key_pair } =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(cert.der().clone()).unwrap();
    let tls = config_with_roots(roots).unwrap();
    let server = ServerConfig::builder_with_provider(tls.crypto_provider().clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(key_pair.serialize_der()).into(),
        )
        .unwrap();
    let server = Arc::new(server);
    for protocol in [
        ProxyProtocol::Http,
        ProxyProtocol::Https,
        ProxyProtocol::Socks5,
    ] {
        for valid in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let proxy = ProxySettings {
                mode: ProxyMode::Custom,
                protocol,
                address: listener.local_addr().unwrap().to_string(),
            };
            let cfg = server.clone();
            let worker = std::thread::spawn(move || {
                let (tcp, _) = listener.accept().unwrap();
                tcp.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
                let mut stream: Box<dyn Tunnel> = if protocol == ProxyProtocol::Https {
                    Box::new(StreamOwned::new(ServerConnection::new(cfg).unwrap(), tcp))
                } else {
                    Box::new(tcp)
                };
                if protocol == ProxyProtocol::Socks5 {
                    let mut greeting = [0; 3];
                    stream.read_exact(&mut greeting).unwrap();
                    assert_eq!(greeting, [5, 1, 0]);
                    stream.write_all(&[5, 0]).unwrap();
                    let mut request = [0; 21];
                    stream.read_exact(&mut request).unwrap();
                    assert_eq!(&request, b"\x05\x01\0\x03\x0eapi.github.com\x01\xbb");
                    stream
                        .write_all(&[5, 0, u8::from(!valid), 1, 127, 0, 0, 1, 1, 2])
                        .unwrap();
                } else {
                    let head = read_http_head(&mut stream).unwrap();
                    assert_eq!(
                        head,
                        "CONNECT api.github.com:443 HTTP/1.1\r\nHost: api.github.com:443\r\n\r\n"
                    );
                    let code = if valid { "200" } else { "2000" };
                    write!(stream, "HTTP/1.1 {code} Tunnel\r\n\r\n").unwrap();
                }
                if valid {
                    stream.write_all(b"ok").unwrap();
                }
                stream.flush().unwrap();
            });
            let active = AtomicBool::new(true);
            let connection = connect_tcp("api.github.com", 443, &proxy, &active, &tls);
            assert_eq!(connection.is_ok(), valid, "{protocol:?}");
            if let Ok(mut tunnel) = connection {
                let mut bytes = [0; 2];
                tunnel.read_exact(&mut bytes).unwrap();
                assert_eq!(&bytes, b"ok");
            }
            worker.join().unwrap();
        }
    }
}
