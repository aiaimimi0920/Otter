//! Real local TLS/WSS verifies authorization denial is terminal, without waiting for error bodies or continuing requests.
use super::*;

#[test]
fn source_progress_denied_without_body_never_reconnects_or_sends_close() {
    let (files, _, _) = pairing::Files::new();
    let (listener, client, tls, pem) = fixture_with_host("127.0.0.1");
    std::fs::write(files.root().join("fixture-ca.pem"), pem).unwrap();
    let (joined, done) = mpsc::channel();
    let peer = std::thread::spawn(move || {
        created(&listener, &tls);
        let mut nonces = std::collections::HashSet::new();
        let mut first = socket(&listener, &tls, &mut nonces);
        frame(&mut first, 1);
        drop(first);
        let mut second = socket(&listener, &tls, &mut nonces);
        frame(&mut second, 2);
        let mut progress = StreamOwned::new(
            ServerConnection::new(tls.clone()).unwrap(),
            accept(&listener),
        );
        let (head, _) = request(&mut progress);
        assert!(head.starts_with("GET /v1/live/sessions/") && !head.contains("/events"));
        deny_without_body(&mut progress);
        // Keep the error body unsent and the connection open; exit must not wait for the three-second HTTP-body deadline.
        done.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    });
    let mut grant = Grant::new(session(&client.origin, u64::MAX));
    let (frames, budget, mut runtime) = start(&client.origin, files.root(), &mut grant);
    spin(|| runtime.test_finished());
    let outcome = runtime.try_join().unwrap();
    assert_eq!(
        outcome.exit,
        Exit::Http(crate::live_relay_http::Error::AuthorizationRequired)
    );
    assert_eq!(outcome.cleanup, Cleanup::AuthorizationEnded);
    assert!(!runtime.ready());
    assert_eq!(budget.used(), 0);
    assert!(!frames.has_consumers());
    joined.send(()).unwrap();
    peer.join().unwrap();
}

#[test]
fn source_close_denied_after_explicit_stop_is_not_unconfirmed_or_retried() {
    let (files, _, _) = pairing::Files::new();
    let (listener, client, tls, pem) = fixture_with_host("127.0.0.1");
    std::fs::write(files.root().join("fixture-ca.pem"), pem).unwrap();
    let (joined, done) = mpsc::channel();
    let (observed, first_frame) = mpsc::channel();
    let peer = std::thread::spawn(move || {
        created(&listener, &tls);
        let mut media = socket(&listener, &tls, &mut std::collections::HashSet::new());
        frame(&mut media, 1);
        observed.send(()).unwrap();
        let mut close = StreamOwned::new(
            ServerConnection::new(tls.clone()).unwrap(),
            accept(&listener),
        );
        let (head, body) = request(&mut close);
        assert!(head.starts_with("POST ") && head.contains("/close HTTP/1.1"));
        assert_eq!(body["envelope"]["sequence"], 2);
        deny_without_body(&mut close);
        done.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    });
    let mut grant = Grant::new(session(&client.origin, u64::MAX));
    let (frames, budget, mut runtime) = start(&client.origin, files.root(), &mut grant);
    // A client-side send does not prove that the real peer observed its frame before Stop.
    let mut peer_observed = false;
    spin(|| {
        peer_observed |= first_frame.try_recv().is_ok();
        peer_observed && runtime.ready()
    });
    runtime.request_stop();
    spin(|| runtime.test_finished());
    let outcome = runtime.try_join().unwrap();
    assert_eq!(outcome.exit, Exit::Stopped);
    assert_eq!(outcome.cleanup, Cleanup::AuthorizationEnded);
    assert_eq!(budget.used(), 0);
    assert!(!frames.has_consumers());
    joined.send(()).unwrap();
    peer.join().unwrap();
}

fn deny_without_body(stream: &mut impl Write) {
    stream
        .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 123\r\nConnection: close\r\n\r\n")
        .unwrap();
    stream.flush().unwrap();
}
