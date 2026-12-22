//! Deterministic tests for single-bake video beautify framing, rounded corners, and pixel budget accounting.
use super::*;

#[test]
fn bakes_backdrop_once_with_aspect_ratio_rounded_corners_and_opaque_output() {
    let cfg = VideoBeautifyConfig {
        enabled: true,
        preset: 1,
        aspect_ratio: VideoAspectRatio::Ratio16x9,
        corner_radius: 10,
        padding: 16,
        shadow: 50,
        smooth_cursor: true,
    };
    let cancel = AtomicBool::new(false);
    let baked = BakedVideoBackdrop::bake(None, [64, 64], cfg, true, &cancel).unwrap();
    let [ow, oh] = baked.out_size;
    assert_eq!(ow % 2, 0);
    assert_eq!(oh % 2, 0);
    assert!(ow > oh && ow >= 96 && oh >= 96);

    let [vx, vy, vw, vh] = baked.inner_rect;
    assert_eq!((vw, vh), (64, 64));

    let inner = [40u8, 120, 220, 255].repeat((vw * vh) as usize);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    baked.compose_frame(&inner, &mut out);
    assert!(out.chunks_exact(4).all(|px| px[3] == 255));

    // Inner center matches the source frame exactly.
    let center = (((vy + vh / 2) * ow + (vx + vw / 2)) * 4) as usize;
    assert_eq!(&out[center..center + 4], &[40, 120, 220, 255]);

    // Inner top-left corner pixel is masked to the backdrop (not raw inner blue-orange).
    let corner = ((vy * ow + vx) * 4) as usize;
    assert_ne!(&out[corner..corner + 3], &[40, 120, 220]);

    // Repeat compose is 100% deterministic.
    let mut out2 = vec![0u8; out.len()];
    baked.compose_frame(&inner, &mut out2);
    assert_eq!(out, out2);
}

#[test]
fn portrait_and_square_framing_fit_4k_without_distorting_the_viewport() {
    for aspect_ratio in [
        VideoAspectRatio::Ratio9x16,
        VideoAspectRatio::Ratio1x1,
        VideoAspectRatio::Ratio4x3,
    ] {
        let cfg = VideoBeautifyConfig {
            enabled: true,
            aspect_ratio,
            ..Default::default()
        };
        let (rw, rh) = aspect_ratio.ratio().unwrap();
        for [sw, sh] in [[3840, 2160], [3839, 2159], [2160, 3840]] {
            let [ow, oh, x, y, w, h] = compute_layout([sw, sh], cfg, true);
            assert!(ow * oh <= 3840 * 2160 && ow % 2 == 0 && oh % 2 == 0);
            assert!(
                (ow * rh).abs_diff(oh * rw) <= 3 * rw.max(rh),
                "{aspect_ratio:?}: {ow}x{oh}"
            );
            assert!((w * sh).abs_diff(h * sw) <= 2 * sw.max(sh));
            assert!(x > 0 && y > 0 && x + w < ow && y + h < oh);
        }
    }
}

#[test]
fn cancellation_aborts_bake_and_releases_budget() {
    let before = pixels::used();
    let cancel = AtomicBool::new(true);
    let cfg = VideoBeautifyConfig {
        enabled: true,
        preset: 2,
        ..Default::default()
    };
    assert!(BakedVideoBackdrop::bake(None, [32, 32], cfg, false, &cancel).is_err());
    assert_eq!(pixels::used(), before);
}
