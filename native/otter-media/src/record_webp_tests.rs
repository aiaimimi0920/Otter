//! Decode synthetic animations back to full canvas pixels, including held
//! times and odd dirty offsets. No file, window, device or clipboard is used.
use super::*;
use image_webp::WebPDecoder;
use std::io::Cursor;

#[test]
fn decoder_reads_lossless_odd_offset_deltas_and_stationary_duration() {
    let stop = AtomicBool::new(false);
    let size = [7, 5];
    let a = [9, 23, 201, 255].repeat(35);
    let mut b = a.clone();
    b[24 * 4..25 * 4].copy_from_slice(&[111, 222, 37, 255]);
    let mut c = b.clone();
    c[4..8].copy_from_slice(&[0, 1, 2, 255]);
    c[34 * 4..].copy_from_slice(&[222, 66, 99, 255]);
    let mut s = Webp::start(Cursor::new(Vec::new()), size, 65536, &stop).unwrap();
    for (p, ms) in [(&a, 17), (&b, 33), (&b, 12), (&c, 61)] {
        s = s.frame(p.clone().into(), ms).unwrap();
    }
    let data = s.finish().unwrap().into_inner();
    assert_eq!(
        u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize + 8,
        data.len()
    );
    let mut frames = Vec::new();
    let mut pos = 12;
    while pos < data.len() {
        let len = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        if &data[pos..pos + 4] == b"ANMF" {
            assert_eq!(data[pos + 23], 2);
            assert_eq!(&data[pos + 24..pos + 28], b"VP8L");
            frames.push(data[pos + 8..pos + 20].to_vec());
        }
        pos += 8 + len + len % 2;
    }
    assert_eq!(pos, data.len());
    assert_eq!(frames.len(), 3);
    assert_eq!(&data[44 + 20..44 + 23], &u24(17));
    // Changed pixel (3,3) has correctly rounded offset (2,2), extent 2x2.
    assert_eq!(frames[1], [1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0]);
    let mut dec = WebPDecoder::new(Cursor::new(data)).unwrap();
    assert_eq!(dec.dimensions(), (7, 5));
    assert_eq!(dec.num_frames(), 3);
    let mut dst = vec![0; dec.output_buffer_size().unwrap()];
    for (p, time) in [(a, 17), (b, 45), (c, 61)] {
        assert_eq!(dec.read_frame(&mut dst).unwrap(), time);
        let stride = dst.len() / 35;
        assert!(stride == 3 || stride == 4);
        for (pixel, bgra) in dst.chunks_exact(stride).zip(p.chunks_exact(4)) {
            assert_eq!(pixel[..3], [bgra[2], bgra[1], bgra[0]]);
            if stride == 4 {
                assert_eq!(pixel[3], 255);
            }
        }
    }
}

#[test]
fn rejects_invalid_target_quota_duration_alpha_and_cancel_without_returning_stream() {
    let stop = AtomicBool::new(false);
    let start = |q| Webp::start(Cursor::new(Vec::new()), [1, 1], q, &stop);
    assert!(Webp::start(Cursor::new(vec![77]), [1, 1], 1024, &stop).is_err());
    assert!(Webp::start(Cursor::new(Vec::new()), [16385, 1], 1024, &stop).is_err());
    assert!(start(43).is_err());
    assert!(start(1024).unwrap().finish().is_err());
    let p = || vec![2, 3, 7, 255].into();
    assert!(start(44).unwrap().frame(p(), 1).is_err());
    // A header must fit in full; even a complete header is not a frame.
    for quota in [44 + 23, 44 + 24] {
        let mut out = Cursor::new(Vec::new());
        let writer = Webp::start(&mut out, [1, 1], quota, &stop).unwrap();
        let err = writer.frame(p(), 1).err().unwrap();
        assert_eq!(err.to_string(), "WebP output quota exceeded");
        assert_eq!(out.position(), if quota == 67 { 44 } else { 68 });
    }
    assert!(start(1024).unwrap().frame(p(), 0).is_err());
    assert!(start(1024)
        .unwrap()
        .frame(vec![1, 2, 3, 127].into(), 10)
        .is_err());
    assert!(start(1024)
        .unwrap()
        .frame(p(), MAX_DURATION_MS)
        .unwrap()
        .frame(p(), 1)
        .is_err());
    let s = start(1024).unwrap().frame(p(), 1).unwrap();
    stop.store(true, Ordering::Release);
    assert!(s.finish().is_err());
    assert!(start(1024).is_err());
}

#[test]
fn final_patch_and_flush_failures_are_not_success() {
    // Both operations are needed for a complete RIFF; neither failure may
    // hand back a seemingly publishable staging object.
    struct Fault {
        inner: Cursor<Vec<u8>>,
        fail_patch: bool,
    }
    impl Write for Fault {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.inner.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("flush fixture"))
        }
    }
    impl Seek for Fault {
        fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
            if self.fail_patch && p == SeekFrom::Start(4) {
                return Err(io::Error::other("seek fixture"));
            }
            self.inner.seek(p)
        }
    }
    for (fail_patch, expected) in [(true, "seek fixture"), (false, "flush fixture")] {
        let stop = AtomicBool::new(false);
        let sink = Fault {
            inner: Cursor::new(Vec::new()),
            fail_patch,
        };
        let s = Webp::start(sink, [1, 1], 1024, &stop)
            .unwrap()
            .frame(vec![1, 2, 3, 255].into(), 20)
            .unwrap();
        assert_eq!(s.finish().err().unwrap().to_string(), expected);
    }
}

#[test]
fn final_flush_does_not_retain_the_last_pixel_frame() {
    use crate::pixels::Storage;
    use std::sync::Weak;

    struct Sink {
        out: Cursor<Vec<u8>>,
        frame: Weak<Storage>,
    }
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.out.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            assert!(self.frame.upgrade().is_none());
            Ok(())
        }
    }
    impl Seek for Sink {
        fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
            self.out.seek(target)
        }
    }

    let stop = AtomicBool::new(false);
    let frame: Pixels = vec![1, 2, 3, 255].into();
    let out = Sink {
        out: Cursor::new(Vec::new()),
        frame: frame.downgrade(),
    };
    Webp::start(out, [1, 1], 1024, &stop)
        .unwrap()
        .frame(frame, 20)
        .unwrap()
        .finish()
        .unwrap();
}
