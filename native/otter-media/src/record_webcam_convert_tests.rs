use super::*;
use std::sync::atomic::AtomicUsize;

fn bgr_to_yuv(b: u8, g: u8, r: u8) -> (u8, u8, u8) {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    let y = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16).clamp(16, 235) as u8;
    let u = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
    let v = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
    (y, u, v)
}

fn color_at(w: u32, h: u32, x: u32, y: u32) -> [u8; 3] {
    let crop = w.min(h);
    let cx = (w - crop) / 2;
    if x < cx || x >= cx + crop {
        return [12, 12, 12]; // Outer 16:9 sidebars must be cropped out.
    }
    if x < w / 2 {
        if y < h / 2 {
            [220, 30, 30]
        } else {
            [30, 210, 40]
        }
    } else if y < h / 2 {
        [30, 40, 220]
    } else {
        [210, 210, 30]
    }
}

#[test]
fn record_webcam_convert_rgb32_nv12_yuy2_center_crops_and_caps_320() {
    let (w, h) = (640u32, 360u32);

    // 1. RGB32 top-down & bottom-up negative stride.
    let mut rgb_top = vec![0u8; (w * h * 4) as usize];
    let mut rgb_bot = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let bgr = color_at(w, h, x, y);
            let off_t = ((y * w + x) * 4) as usize;
            let off_b = (((h - 1 - y) * w + x) * 4) as usize;
            rgb_top[off_t..off_t + 4].copy_from_slice(&[bgr[0], bgr[1], bgr[2], 0]);
            rgb_bot[off_b..off_b + 4].copy_from_slice(&[bgr[0], bgr[1], bgr[2], 128]);
        }
    }
    for stride in [(w * 4) as i32, -((w * 4) as i32)] {
        let src = if stride > 0 { &rgb_top } else { &rgb_bot };
        let frame = convert_square(WebcamPixelFormat::Rgb32, src, w, h, stride).unwrap();
        assert_eq!(frame.side(), 320);
        assert!(frame.bgra().chunks_exact(4).all(|p| p[3] == 255));
        let tl = &frame.bgra()[((40 * 320 + 40) * 4) as usize..((40 * 320 + 40) * 4 + 4) as usize];
        let tr =
            &frame.bgra()[((40 * 320 + 280) * 4) as usize..((40 * 320 + 280) * 4 + 4) as usize];
        assert!(
            tl[0] > 180 && tl[2] < 60,
            "top-left must be blue, got {tl:?}"
        );
        assert!(
            tr[2] > 180 && tr[0] < 60,
            "top-right must be red, got {tr:?}"
        );
    }

    // 2. NV12 16:9 sample -> 1:1 center-cropped 320x320.
    let mut nv12 = vec![0u8; (w * h * 3 / 2) as usize];
    let uv_base = (w * h) as usize;
    for y in 0..h {
        for x in 0..w {
            let [b, g, r] = color_at(w, h, x, y);
            let (yy, uu, vv) = bgr_to_yuv(b, g, r);
            nv12[(y * w + x) as usize] = yy;
            if y % 2 == 0 && x % 2 == 0 {
                let uv_off = uv_base + (y / 2 * w + x) as usize;
                nv12[uv_off] = uu;
                nv12[uv_off + 1] = vv;
            }
        }
    }
    let nv_frame = convert_square(WebcamPixelFormat::Nv12, &nv12, w, h, w as i32).unwrap();
    assert_eq!(nv_frame.side(), 320);
    assert!(nv_frame.bgra().chunks_exact(4).all(|p| p[3] == 255));
    let bl = &nv_frame.bgra()[((280 * 320 + 40) * 4) as usize..((280 * 320 + 40) * 4 + 4) as usize];
    assert!(
        bl[1] > 170 && bl[0] < 70 && bl[2] < 70,
        "bottom-left must be green, got {bl:?}"
    );

    // 3. YUY2 16:9 sample -> 1:1 center-cropped 320x320.
    let mut yuy2 = vec![0u8; (w * h * 2) as usize];
    for y in 0..h {
        for x in (0..w).step_by(2) {
            let [b0, g0, r0] = color_at(w, h, x, y);
            let [b1, g1, r1] = color_at(w, h, x + 1, y);
            let (y0, u0, v0) = bgr_to_yuv(b0, g0, r0);
            let (y1, _, _) = bgr_to_yuv(b1, g1, r1);
            let off = ((y * w + x) * 2) as usize;
            yuy2[off..off + 4].copy_from_slice(&[y0, u0, y1, v0]);
        }
    }
    let yuy_frame = convert_square(WebcamPixelFormat::Yuy2, &yuy2, w, h, (w * 2) as i32).unwrap();
    assert_eq!(yuy_frame.side(), 320);
    let br =
        &yuy_frame.bgra()[((280 * 320 + 280) * 4) as usize..((280 * 320 + 280) * 4 + 4) as usize];
    assert!(
        br[0] > 170 && br[1] > 170 && br[2] < 70,
        "bottom-right must be cyan, got {br:?}"
    );
}

#[test]
fn record_webcam_zero_idle_gate_and_latest_slot_release() {
    let calls = AtomicUsize::new(0);
    let res = open_if_authorized(false, || {
        calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    })
    .unwrap();
    assert!(res.is_none());
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    let frame = convert_square(
        WebcamPixelFormat::Rgb32,
        &[10, 20, 30, 255].repeat(64 * 64),
        64,
        64,
        256,
    )
    .unwrap();
    let slot = LatestWebcamFrame::default();
    slot.set_active(true);
    slot.publish(frame);
    assert_eq!(slot.seq(), 1);
    assert!(slot.latest().1.is_some());

    slot.mark_disconnected();
    assert!(!slot.is_active());
    assert!(slot.take_disconnected());
    assert!(!slot.take_disconnected());
    assert!(slot.latest().1.is_none());
}

#[test]
fn record_webcam_convert_rejects_invalid_inputs_and_preserves_small_squares() {
    assert!(convert_square(WebcamPixelFormat::Rgb32, &[0; 16], 0, 4, 16).is_err());
    assert!(convert_square(WebcamPixelFormat::Rgb32, &[0; 16], 4, 0, 16).is_err());
    assert!(convert_square(WebcamPixelFormat::Rgb32, &[0; 16], 4, 4, 8).is_err());
    assert!(convert_square(WebcamPixelFormat::Rgb32, &[0; 32], 4, 4, 16).is_err());
    assert!(convert_square(WebcamPixelFormat::Nv12, &[0; 64], 4, 4, -4).is_err());
    assert!(convert_square(WebcamPixelFormat::Yuy2, &[0; 16], 4, 4, 8).is_err());

    let small_src = [55u8, 120, 210, 0].repeat(96 * 96);
    let small = convert_square(WebcamPixelFormat::Rgb32, &small_src, 96, 96, 96 * 4).unwrap();
    assert_eq!(small.side(), 96);
    assert_eq!(&small.bgra()[0..4], &[55, 120, 210, 255]);

    let slot = LatestWebcamFrame::default();
    slot.set_active(true);
    let f1 = convert_square(WebcamPixelFormat::Rgb32, &small_src, 96, 96, 96 * 4).unwrap();
    let f2 = convert_square(WebcamPixelFormat::Rgb32, &small_src, 96, 96, 96 * 4).unwrap();
    slot.publish(f1);
    assert_eq!(slot.seq(), 1);
    slot.publish(f2);
    assert_eq!(slot.seq(), 2);
    assert_eq!(slot.latest().0, 2);
    slot.clear();
    assert_eq!(slot.seq(), 3);
    assert!(slot.latest().1.is_none());

    let authorized = open_if_authorized(true, || Ok(42usize)).unwrap();
    assert_eq!(authorized, Some(42));
}
