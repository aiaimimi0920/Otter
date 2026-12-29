//! In-memory HTTP payloads; no proxy, socket, staging or real update access.
use super::*;
use std::sync::atomic::AtomicBool;

struct Probe<'a> {
    wire: &'a [u8],
    meter: &'a DownloadProgress,
    samples: Vec<DownloadBytes>,
}

impl Read for Probe<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.samples.push(self.meter.snapshot());
        let n = buf.len().min(2);
        self.wire.read(&mut buf[..n])
    }
}

#[test]
fn download_progress_counts_partial_payload_not_chunk_metadata() {
    let chunked = b"4;extra=yes\r\nOtTe\r\n1\r\nr\r\n0\r\n\r\n";
    for (case, wire, total, chunks) in [
        ("fixed", b"OtTer".as_slice(), Some(5), false),
        ("chunked", chunked.as_slice(), None, true),
        ("close", b"OtTer".as_slice(), None, false),
    ] {
        let meter = DownloadProgress::default();
        let mut probe = Probe {
            wire,
            meter: &meter,
            samples: vec![],
        };
        let body = read(&mut probe, 5, total, chunks, Some(&meter)).unwrap();
        assert_eq!(body, b"OtTer", "{case}");
        assert!(probe.wire.is_empty(), "{case}");
        probe.samples.push(meter.snapshot());
        probe.samples.dedup();
        let expected = [0, 2, 4, 5].map(|received| DownloadBytes { received, total });
        assert_eq!(probe.samples, expected, "{case}");
    }
}

#[test]
fn download_progress_does_not_credit_truncated_or_rejected_payload() {
    for (case, wire, len, chunks, received, total) in [
        ("fixed EOF", "abc", Some(4), false, 3, Some(4)),
        ("chunk EOF", "4\r\nabc", None, true, 3, None),
        (
            "chunk overflow",
            "2\r\nab\r\n3\r\ncde\r\n",
            None,
            true,
            2,
            None,
        ),
        ("length conflict", "abcd", Some(4), true, 0, None),
        ("too large", "abcde", Some(5), false, 0, None),
        ("size mismatch", "abc", Some(3), false, 0, None),
        ("close overflow", "abcde", None, false, 0, None),
    ] {
        let meter = DownloadProgress::default();
        assert!(
            read(&mut wire.as_bytes(), 4, len, chunks, Some(&meter)).is_err(),
            "{case}"
        );
        assert_eq!(
            meter.snapshot(),
            DownloadBytes { received, total },
            "{case}"
        );
    }
    let mut cancelled = super::super::Cancellable {
        inner: b"abcd".as_slice(),
        alive: &AtomicBool::new(false),
    };
    let meter = DownloadProgress::default();
    assert!(read(&mut cancelled, 4, Some(4), false, Some(&meter)).is_err());
    assert_eq!(
        meter.snapshot(),
        DownloadBytes {
            received: 0,
            total: Some(4)
        }
    );
    assert_eq!(cancelled.inner, b"abcd");
}
