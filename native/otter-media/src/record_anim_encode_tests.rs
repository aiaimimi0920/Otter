//! All frames and I/O are synthetic. WIC is an independent GIF reader, not
//! a loopback through our LZW implementation. No display or file is opened.
use super::*;
#[cfg(windows)]
unsafe fn decode(bytes: &[u8]) -> Vec<([u32; 2], Vec<u8>)> {
    use windows::Win32::{Graphics::Imaging::*, System::Com::*};
    CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let _apt = Apartment;
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
    let stream = wic.CreateStream().unwrap();
    stream.InitializeFromMemory(bytes).unwrap();
    let decoder = wic
        .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
        .unwrap();
    (0..decoder.GetFrameCount().unwrap())
        .map(|n| {
            let f = decoder.GetFrame(n).unwrap();
            let (mut w, mut h) = (0, 0);
            f.GetSize(&mut w, &mut h).unwrap();
            let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &f).unwrap();
            let mut out = vec![0; (w * h * 4) as usize];
            source
                .CopyPixels(std::ptr::null(), w * 4, &mut out)
                .unwrap();
            ([w, h], out)
        })
        .collect()
}
#[cfg(windows)]
#[test]
fn wic_decodes_full_grayscale_ramp_without_tint_and_preserves_delta_holes() {
    let stop = AtomicBool::new(false);
    let ramp: Vec<_> = (0..=255u8).flat_map(|v| [v, v, v, 255]).collect();
    let mut updated = ramp.clone();
    updated[..4].copy_from_slice(&[255; 4]);
    updated[8..12].copy_from_slice(&[0, 0, 0, 255]);
    let bytes = Gif::start(Vec::new(), [256, 1], 8192, &stop)
        .unwrap()
        .frame(ramp.into(), 4)
        .unwrap()
        .frame(updated.into(), 5)
        .unwrap()
        .finish()
        .unwrap();
    let frames = unsafe { decode(&bytes) };
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].0, [256, 1]);
    for (v, p) in (0..=255u8).zip(frames[0].1.chunks_exact(4)) {
        assert_eq!(p, [p[0], p[0], p[0], 255], "tint at {v}");
        assert!(p[0].abs_diff(v) <= 1, "lost gradation at {v}: {p:?}");
    }
    assert_eq!(&frames[0].1[..4], &[0, 0, 0, 255]);
    assert_eq!(&frames[0].1[1020..], &[255; 4]);
    assert_eq!(
        frames[1],
        ([3, 1], vec![255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 255])
    );
}
#[cfg(windows)]
#[test]
fn wic_decodes_high_entropy_pixels_local_palette_dirty_pixels_and_idle_time() {
    let stop = AtomicBool::new(false);
    let mut seed = 89u32;
    let input: Vec<_> = (0..256 * 128)
        .flat_map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let g = ((seed >> 24) % 251) as u8;
            [g, g, g, 255]
        })
        .collect();
    let first: Pixels = input.clone().into();
    let lease = first.downgrade();
    let mut edited = input.clone();
    let start = (10 * 256 + 11) * 4;
    edited[start..start + 4].copy_from_slice(&[0, 0, 255, 255]);
    edited[start + 8..start + 12].copy_from_slice(&[255, 0, 0, 255]);
    let second: Pixels = edited.into();
    let encoder = Gif::start(Vec::new(), [256, 128], 100_000, &stop)
        .unwrap()
        .frame(first, 3)
        .unwrap()
        .frame(second.clone(), 4)
        .unwrap();
    assert!(lease.upgrade().is_none(), "no retained raw frame history");
    let bytes = encoder.frame(second, 7).unwrap().finish().unwrap();
    assert_eq!(&bytes[..6], b"GIF89a");
    assert_eq!(bytes.last(), Some(&0x3b));
    for delay in [3, 4, 7] {
        assert!(bytes
            .windows(8)
            .any(|b| b == [0x21, 0xf9, 4, 5, delay, 0, 0, 0]));
    }
    assert!(bytes
        .windows(10)
        .any(|b| b[..9] == [0x2c, 11, 0, 10, 0, 3, 0, 1, 0]));
    let frames = unsafe { decode(&bytes) };
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0], ([256, 128], input));
    assert_eq!(
        frames[1],
        ([3, 1], vec![0, 0, 255, 255, 0, 0, 0, 0, 255, 0, 0, 255])
    );
    assert_eq!(frames[2], ([1, 1], vec![0; 4]));
}
#[test]
fn quota_cancel_and_flush_error_never_finalize_a_partial_recording() {
    let stop = AtomicBool::new(false);
    let pix: Pixels = vec![3, 4, 5, 255].into();
    let mut bytes = Vec::new();
    let header = Gif::start(&mut bytes, [1, 1], 40, &stop).unwrap();
    assert!(header.frame(pix.clone(), 1).is_err());
    assert!(bytes.len() <= 40 && bytes.last() != Some(&0x3b));
    let mut output = Vec::new();
    let limit_cs = u16::try_from(crate::record_webp::MAX_DURATION_MS / 10).unwrap();
    let writer = Gif::start(&mut output, [1, 1], 4096, &stop)
        .unwrap()
        .frame(pix.clone(), limit_cs)
        .unwrap();
    assert!(writer.frame(pix.clone(), 1).is_err());
    assert_ne!(output.last(), Some(&0x3b));
    let mut output = Vec::new();
    let writer = Gif::start(&mut output, [1, 1], 4096, &stop)
        .unwrap()
        .frame(pix.clone(), 4)
        .unwrap();
    stop.store(true, Ordering::Release);
    assert!(writer.finish().is_err());
    assert_ne!(output.last(), Some(&0x3b));
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("synthetic flush failure"))
        }
    }
    stop.store(false, Ordering::Release);
    let err = Gif::start(Broken, [1, 1], 4096, &stop)
        .unwrap()
        .frame(pix, 2)
        .unwrap()
        .finish()
        .err()
        .expect("flush failure must not return a completed stream");
    assert_eq!(err.to_string(), "synthetic flush failure");
}

#[test]
fn final_flush_does_not_retain_the_last_pixel_frame() {
    use crate::pixels::Storage;
    use std::sync::Weak;

    struct Sink {
        frame: Weak<Storage>,
        flushed: bool,
    }
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            assert!(self.frame.upgrade().is_none());
            self.flushed = true;
            Ok(())
        }
    }
    let stop = AtomicBool::new(false);
    let frame: Pixels = vec![1, 2, 3, 255].into();
    let weak = frame.downgrade();
    let sink = Sink {
        frame: weak.clone(),
        flushed: false,
    };
    let writer = Gif::start(sink, [1, 1], 1024, &stop)
        .unwrap()
        .frame(frame, 20)
        .unwrap();
    assert!(weak.upgrade().is_some(), "encoder owns the admitted frame");
    assert!(writer.finish().unwrap().flushed);
}
