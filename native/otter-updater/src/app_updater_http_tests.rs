//! HTTP framing and interrupted transport tests. Proxy negotiation uses real sockets separately.
use super::*;
#[test]
fn redirects_and_incomplete_or_ambiguous_bodies_fail_closed() {
    let cdn =
        "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sig=test";
    for url in [
        "https://github.com:444/aiaimimi0920/Otter/releases/download/v1.0.0/a.zip",
        "https://github.com/other/Otter/releases/download/v1.0.0/a.zip",
        "https://objects.githubusercontent.com/unrelated",
        "https://api.github.com/other",
    ] {
        assert!(!is_allowed_release_url(url));
    }
    assert!(!allowed_hop(super::super::LATEST_API_URL, cdn));
    assert!(allowed_hop(
        "https://github.com/aiaimimi0920/Otter/releases/download/v1.0.0/a.zip",
        cdn
    ));
    assert!(read_body(&mut &b"a"[..], 2, Some(2), false).is_err());
    assert!(read_body(&mut &b"ab"[..], 2, Some(2), true).is_err());
    for bad in ["0\r\n", "1\r\naXX0\r\n\r\n", "2\r\nab\r\n0\r\n!!"] {
        assert!(read_chunked(&mut bad.as_bytes(), 10).is_err());
    }
    let mut reader = Cancellable {
        inner: &b"hi"[..],
        alive: &AtomicBool::new(false),
    };
    assert!(read_body(&mut reader, 2, Some(2), false).is_err());
}

#[test]
fn closed_preferences_stop_transport_reads_writes_and_flushes() {
    let alive = AtomicBool::new(false);
    let mut stream = Cancellable {
        inner: std::io::Cursor::new(vec![1, 2, 3]),
        alive: &alive,
    };
    let mut bytes = [0; 2];
    assert!(stream.read_exact(&mut bytes).is_err());
    assert!(stream.write_all(b"x").is_err());
    assert!(stream.flush().is_err());
    assert_eq!(stream.inner.position(), 0);
    assert_eq!(stream.inner.into_inner(), [1, 2, 3]);
}
