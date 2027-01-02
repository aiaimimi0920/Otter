//! Real loopback TLS/HTTP fixtures without user-credential or online Loom access.
use super::*;
use rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig, ServerConnection};

#[cfg(test)]
#[path = "device_approval_http_tests.rs"]
mod approval;

#[cfg(test)]
#[path = "device_authorization_owner_tests.rs"]
mod authorization_owner;

#[cfg(test)]
#[path = "device_authorization_runtime_http_tests.rs"]
mod authorization_runtime;
#[cfg(any(test, feature = "test-support"))]
#[path = "live_relay_http_tests.rs"]
pub mod live_control;

#[cfg(test)]
#[path = "tile_surface_action_http_tests.rs"]
mod tile_actions;

#[cfg(test)]
#[path = "tile_terminal_failure_tests.rs"]
mod tile_failure;

#[cfg(test)]
#[path = "tile_identification_http_tests.rs"]
mod tile_identification;
#[cfg(test)]
#[path = "tile_surface_http_tests.rs"]
mod tile_surface;
pub use live_control::session;
#[cfg(any(test, feature = "test-support"))]
#[path = "device_pairing_http_tests.rs"]
pub mod pairing;
use std::{
    io::{self, Write},
    net::TcpListener,
};

pub fn fixture() -> (TcpListener, Client, Arc<ServerConfig>) {
    let (listener, client, config, _) = fixture_with_pem();
    (listener, client, config)
}
pub fn fixture_with_pem() -> (TcpListener, Client, Arc<ServerConfig>, String) {
    fixture_with_host("localhost")
}
/// Targeted repeated-configuration-resolution tests may select an explicit loopback IP; defaults still cover localhost/SNI contracts without extending deadlines.
pub fn fixture_with_host(host: &str) -> (TcpListener, Client, Arc<ServerConfig>, String) {
    fixture_on(host, TcpListener::bind("127.0.0.1:0").unwrap())
}

/// Configured workers resolve localhost again instead of using the fixture's
/// prepared client. Bind their preferred loopback to avoid a failed first dial.
/// Keep the DNS name for SNI and CA scoping; never listen on a nonlocal address.
pub fn resolved_localhost_fixture() -> (TcpListener, Client, Arc<ServerConfig>, String) {
    let cancel = crate::device_request_cancel::Cancel::new();
    let addresses = crate::loom_address_resolver::resolve("localhost", 443, &cancel).unwrap();
    assert!(addresses.iter().all(|addr| addr.ip().is_loopback()));
    let listener = TcpListener::bind((addresses[0].ip(), 0)).unwrap();
    fixture_on("localhost", listener)
}

fn fixture_on(
    host: &str,
    listener: TcpListener,
) -> (TcpListener, Client, Arc<ServerConfig>, String) {
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let rcgen::CertifiedKey { cert, key_pair } =
        rcgen::generate_simple_self_signed(vec![host.into()]).unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(cert.der().clone()).unwrap();
    let config =
        ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivatePkcs8KeyDer::from(key_pair.serialize_der()).into(),
            )
            .unwrap();
    let client = Client::new(
        &format!("https://{host}:{}", address.port()),
        roots,
        vec![address],
    )
    .unwrap();
    let pem = format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, cert.der())
    );
    (listener, client, Arc::new(config), pem)
}
pub fn accept(listener: &TcpListener) -> BridgeStream {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match listener.accept() {
            Ok((tcp, _)) => return BridgeStream::new(tcp, deadline).unwrap(),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("fixture: {e}"),
        }
    }
}
pub fn request(stream: &mut (impl Read + Write)) -> (String, serde_json::Value) {
    request_result(stream).unwrap()
}
// Cancellation peers may receive actual socket closure; old entry points still unwrap, with unchanged parsing/size assertions.
pub fn request_result(stream: &mut (impl Read + Write)) -> io::Result<(String, serde_json::Value)> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        assert!(head.len() < 16384);
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let length: usize = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().unwrap())
        })
        .unwrap_or(0);
    let maximum = if head.starts_with("POST /v1/art/local/service/submit-images HTTP/1.1\r\n")
        || head.starts_with("POST /v1/art/local/service/submit-image-output HTTP/1.1\r\n")
    {
        crate::live_relay_http::art_prepare::service::MAX_IMAGE_REQUEST
    } else if head.starts_with("POST /v1/projections/v2/create HTTP/1.1\r\n")
        || head.starts_with("POST /v1/projections/v2/update HTTP/1.1\r\n")
    {
        6 * 1024 * 1024
    } else {
        16383
    };
    assert!(length <= maximum);
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    let body = if body.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    Ok((head, body))
}
pub fn reply(stream: &mut impl Write, status: u16, body: &[u8]) {
    reply_result(stream, status, body).unwrap();
}
pub fn reply_result(stream: &mut impl Write, status: u16, body: &[u8]) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
#[test]
fn actual_https_two_post_exchange_validates_proof_and_issues_session() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let (listener, client, config) = fixture();
    let mut identity = Identity::generate().unwrap();
    identity.bind("device-1").unwrap();
    let public = STANDARD.decode(identity.public_key().unwrap()).unwrap();
    let peer = std::thread::spawn(move || {
        let mut stream = StreamOwned::new(
            ServerConnection::new(config.clone()).unwrap(),
            accept(&listener),
        );
        let (head, body) = request(&mut stream);
        assert!(head.starts_with("POST /v1/device-sessions/challenges HTTP/1.1"));
        assert_eq!(body, serde_json::json!({"deviceId":"device-1"}));
        reply(
            &mut stream,
            200,
            br#"{"deviceId":"device-1","challengeId":"id","challenge":"value"}"#,
        );
        drop(stream);
        let mut stream =
            StreamOwned::new(ServerConnection::new(config).unwrap(), accept(&listener));
        let (head, body) = request(&mut stream);
        assert!(head.starts_with("POST /v1/device-sessions HTTP/1.1"));
        let message = format!(
            "loom.device-session.v1\ndevice-1\nid\nvalue\n{}",
            body["clientNonce"].as_str().unwrap()
        );
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
            .verify(
                message.as_bytes(),
                &STANDARD
                    .decode(body["signature"].as_str().unwrap())
                    .unwrap(),
            )
            .unwrap();
        reply(&mut stream, 200, br#"{"deviceId":"device-1","token":"fixture-secret","expiresAtMs":18446744073709551615}"#);
    });
    let mut handles = Vec::new();
    let session = client
        .issue_once(&identity, &AtomicBool::new(false), |handle| {
            handles.push(handle)
        })
        .unwrap();
    assert_eq!(handles.len(), 2);
    assert_eq!(session.token_for(&client.origin, 0), Ok("fixture-secret"));
    peer.join().unwrap();
}

#[cfg(test)]
#[test]
fn actual_http_redirect_and_pending_are_returned_without_followup_requests() {
    for status in [302, 403] {
        let (listener, client, config) = fixture();
        let location = format!("{}/must-not-follow", client.origin);
        let peer = std::thread::spawn(move || {
            let mut stream =
                StreamOwned::new(ServerConnection::new(config).unwrap(), accept(&listener));
            let (head, _) = request(&mut stream);
            assert!(head.starts_with("POST /v1/device-sessions/challenges HTTP/1.1\r\n"));
            let body = br#"{"error":{"code":"device_not_authorized"}}"#;
            write!(stream, "HTTP/1.1 {status} Fixture\r\nLocation: {location}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(body).unwrap();
            stream.flush().unwrap();
            listener
        });
        let mut identity = Identity::generate().unwrap();
        identity.bind("device-1").unwrap();
        let result = client
            .issue_once(&identity, &AtomicBool::new(false), |_| {})
            .err();
        assert_eq!(
            result,
            Some(Error::Protocol(if status == 403 {
                device_session_attempt::Error::PendingApproval
            } else {
                device_session_attempt::Error::Http(status)
            }))
        );
        let listener = peer.join().unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock,
            "unexpected connection after HTTP {status}"
        );
    }
}

#[cfg(test)]
#[test]
fn actual_http_content_length_and_chunked_bodies_are_bounded() {
    for chunked in [false, true] {
        let (listener, client, config) = fixture();
        let peer = std::thread::spawn(move || {
            let mut stream =
                StreamOwned::new(ServerConnection::new(config).unwrap(), accept(&listener));
            request(&mut stream);
            if chunked {
                let body = vec![b'x'; device_session_attempt::MAX_RESPONSE + 1];
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
                    body.len()
                )
                .unwrap();
                let _ = stream.write_all(&body);
                let _ = stream.write_all(b"\r\n0\r\n\r\n");
            } else {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 262145\r\n\r\n").unwrap();
            }
            let _ = stream.flush();
        });
        assert_eq!(
            client
                .post(
                    device_session_attempt::CHALLENGE_PATH,
                    b"{}",
                    &AtomicBool::new(false),
                    &mut |_| {}
                )
                .err(),
            Some(Error::Limit)
        );
        peer.join().unwrap();
    }
}

#[cfg(test)]
#[test]
fn actual_tls_untrusted_certificate_is_rejected() {
    let (listener, mut client, config) = fixture();
    client.tls = Arc::new(
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(RootCertStore::empty())
            .with_no_client_auth(),
    );
    let peer = std::thread::spawn(move || {
        let mut tls = ServerConnection::new(config).unwrap();
        let mut stream = accept(&listener);
        assert!(tls.complete_io(&mut stream).is_err());
    });
    assert_eq!(
        client
            .post(
                device_session_attempt::CHALLENGE_PATH,
                b"{}",
                &AtomicBool::new(false),
                &mut |_| {}
            )
            .err(),
        Some(Error::Tls)
    );
    peer.join().unwrap();
}

#[cfg(test)]
#[test]
fn cancellation_before_tls_and_absolute_response_deadline_are_enforced() {
    let (listener, client, _) = fixture();
    let stop = AtomicBool::new(false);
    assert_eq!(
        client
            .post(
                device_session_attempt::CHALLENGE_PATH,
                b"{}",
                &stop,
                &mut |interrupt| {
                    stop.store(true, Ordering::Release);
                    interrupt.cancel().unwrap();
                }
            )
            .err(),
        Some(Error::Stopped)
    );
    drop(listener);
    let (listener, client, config) = fixture();
    let peer = std::thread::spawn(move || {
        let mut stream =
            StreamOwned::new(ServerConnection::new(config).unwrap(), accept(&listener));
        request(&mut stream);
        std::thread::sleep(Duration::from_millis(500));
    });
    assert_eq!(
        client
            .post_until(
                device_session_attempt::CHALLENGE_PATH,
                b"{}",
                &AtomicBool::new(false),
                &mut |_| {},
                Instant::now() + Duration::from_millis(200)
            )
            .err(),
        Some(Error::Deadline)
    );
    peer.join().unwrap();
}

#[cfg(test)]
#[test]
fn interrupt_aborts_an_actual_pending_http_response() {
    let (listener, client, config) = fixture();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let peer = std::thread::spawn(move || {
        let mut stream =
            StreamOwned::new(ServerConnection::new(config).unwrap(), accept(&listener));
        request(&mut stream);
        ready_tx.send(()).unwrap();
        let mut byte = [0];
        assert!(stream.read(&mut byte).map_or(true, |n| n == 0));
    });
    let stop = Arc::new(AtomicBool::new(false));
    let task_stop = stop.clone();
    let (handle_tx, handle_rx) = std::sync::mpsc::channel();
    let task = std::thread::spawn(move || {
        client
            .post(
                device_session_attempt::CHALLENGE_PATH,
                b"{}",
                &task_stop,
                &mut |handle| handle_tx.send(handle).unwrap(),
            )
            .err()
    });
    let handle = handle_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let start = Instant::now();
    stop.store(true, Ordering::Release);
    handle.cancel().unwrap();
    assert_eq!(task.join().unwrap(), Some(Error::Stopped));
    assert!(start.elapsed() < Duration::from_secs(2));
    peer.join().unwrap();
}

#[cfg(test)]
#[test]
fn actual_certificate_hostname_and_header_limits_are_enforced() {
    let (listener, mut client, config) = fixture();
    client.url = Url::parse(&format!(
        "https://127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    ))
    .unwrap();
    let peer = std::thread::spawn(move || {
        let mut tls = ServerConnection::new(config).unwrap();
        assert!(tls.complete_io(&mut accept(&listener)).is_err());
    });
    assert_eq!(
        client
            .post(
                device_session_attempt::CHALLENGE_PATH,
                b"{}",
                &AtomicBool::new(false),
                &mut |_| {}
            )
            .err(),
        Some(Error::Tls)
    );
    peer.join().unwrap();
    let (listener, client, config) = fixture();
    let peer = std::thread::spawn(move || {
        let mut stream =
            StreamOwned::new(ServerConnection::new(config).unwrap(), accept(&listener));
        request(&mut stream);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nX-Oversized: {}\r\nContent-Length: 0\r\n\r\n",
            "a".repeat(20 * 1024)
        );
        let _ = stream.flush();
    });
    assert_eq!(
        client
            .post(
                device_session_attempt::CHALLENGE_PATH,
                b"{}",
                &AtomicBool::new(false),
                &mut |_| {}
            )
            .err(),
        Some(Error::Http)
    );
    peer.join().unwrap();
}

#[cfg(test)]
#[test]
fn image_body_budget_never_expands_ordinary_or_unauthenticated_request_paths() {
    let (_listener, client, _config) = fixture();
    let credentials = Some(("fixture", "0123456789abcdefghijklmnopqrstuv"));
    let mut body = vec![b' '; 1024 * 1024 - 1];
    body.extend_from_slice(b"{}");
    // Expire the transport deadline: Deadline means request preflight accepted the input
    // without connecting; Request still means the input was rejected before transport.
    let check = |method, path, body: &[u8], device, expected| {
        let actual = client
            .exchange(
                Request {
                    method,
                    path,
                    body,
                    device,
                    limit: 1024,
                },
                &AtomicBool::new(false),
                &mut |_| panic!("preflight must never connect"),
                Instant::now(),
            )
            .err();
        assert_eq!(actual, Some(expected), "{method} {path}");
    };
    for (path, queried_path) in [
        (
            "/v1/art/local/service/submit-images",
            "/v1/art/local/service/submit-images?admin=true",
        ),
        (
            "/v1/art/local/service/submit-image-output",
            "/v1/art/local/service/submit-image-output?admin=true",
        ),
    ] {
        check("POST", path, &body, credentials, Error::Deadline);
        check("POST", path, &body, None, Error::Request);
        check("POST", queried_path, &body, credentials, Error::Request);
        check("GET", path, b"{}", credentials, Error::Request);
        check("GET", path, b"", credentials, Error::Deadline);
    }
    for path in [
        "/v1/art/local/service/submit",
        "/v1/art/local/service/poll-image-output",
    ] {
        check("POST", path, &body, credentials, Error::Request);
        check("POST", path, &body[1..], credentials, Error::Deadline);
    }
}
