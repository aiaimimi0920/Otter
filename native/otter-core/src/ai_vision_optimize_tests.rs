//! Unit tests for AI visual token optimization: trim, downscale-only, and 0..=1000 remapping.
use super::*;
use crate::wave3_prefs::{AiMaxLongEdge, AiVisionPrefs};

fn solid_canvas(w: u32, h: u32, bg: [u8; 4]) -> Vec<u8> {
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        buf.extend_from_slice(&bg);
    }
    buf
}

fn fill_rect(buf: &mut [u8], w: u32, x0: u32, y0: u32, rw: u32, rh: u32, px: [u8; 4]) {
    for y in y0..(y0 + rh) {
        for x in x0..(x0 + rw) {
            let i = ((y * w + x) * 4) as usize;
            buf[i..i + 4].copy_from_slice(&px);
        }
    }
}

#[test]
fn opposing_solid_bands_are_not_a_margin_and_cancellation_yields_no_image() {
    for (width, height) in [(60, 120), (120, 60)] {
        let mut buf = solid_canvas(120, 120, [0, 0, 0, 255]);
        fill_rect(&mut buf, 120, 0, 0, width, height, [255; 4]);
        assert_eq!(
            detect_solid_margin_trim(120, 120, &buf),
            Transform::identity(120, 120).trim
        );
        assert!(optimize_cancellable(
            120,
            120,
            &buf,
            AiVisionPrefs::default(),
            &AtomicBool::new(true)
        )
        .is_none());
    }
}

#[test]
fn trims_4k_solid_margins_keeps_breathing_room_and_remaps_coords() {
    let (w, h) = (3840u32, 2160u32);
    let mut buf = solid_canvas(w, h, [18, 22, 28, 255]);
    // Content spans [400..3440, 200..1960] -> with 8px breathing margin: [392..3448, 192..1968]
    fill_rect(&mut buf, w, 400, 200, 3040, 1760, [240, 240, 240, 255]);
    // Add crisp dark stripe inside content to verify contrast survives downscale.
    fill_rect(&mut buf, w, 1900, 1000, 40, 160, [10, 10, 10, 255]);
    // Tolerance <= 2 jitter on outer border must still trim.
    buf[0] = 20;

    let opt = optimize_pbgra(w, h, &buf, AiVisionPrefs::default()).unwrap();
    assert!(opt.transform.solid_margin_trimmed);
    assert_eq!(
        opt.transform.trim,
        TrimRect {
            x: 392,
            y: 192,
            width: 3056,
            height: 1776,
        }
    );
    assert_eq!(opt.width, 1568);
    assert!(opt.height <= 1568 && opt.height > 800);
    assert_eq!(opt.transform.physical_size, [3840, 2160]);
    assert_eq!(opt.transform.output_size, [opt.width, opt.height]);

    // Center of content (1920, 1080) maps straight to (~500, ~500) in 0..=1000.
    let out_pt = opt.transform.map_point([1920.0, 1080.0]);
    let norm = opt.transform.normalize_1000(out_pt);
    assert!((norm[0] as i32 - 500).abs() <= 2, "norm={norm:?}");
    assert!((norm[1] as i32 - 500).abs() <= 2, "norm={norm:?}");

    // Top-left content corner (400, 200) sits near (0, 0) within breathing margin.
    let tl = opt
        .transform
        .normalize_1000(opt.transform.map_point([400.0, 200.0]));
    assert!(tl[0] <= 5 && tl[1] <= 10, "tl={tl:?}");
}

#[test]
fn never_upscales_small_images_and_preserves_all_solid_or_fixture_images() {
    let small = solid_canvas(64, 64, [31, 77, 95, 255]);
    let opt = optimize_pbgra(64, 64, &small, AiVisionPrefs::default()).unwrap();
    assert_eq!((opt.width, opt.height), (64, 64));
    assert!(!opt.transform.solid_margin_trimmed);

    let all_solid = solid_canvas(400, 300, [10, 10, 10, 255]);
    let opt_solid = optimize_pbgra(400, 300, &all_solid, AiVisionPrefs::default()).unwrap();
    assert_eq!((opt_solid.width, opt_solid.height), (400, 300));
    assert!(!opt_solid.transform.solid_margin_trimmed);

    let mid = solid_canvas(1200, 800, [255, 255, 255, 255]);
    let opt_compact = optimize_pbgra(
        1200,
        800,
        &mid,
        AiVisionPrefs {
            max_long_edge: AiMaxLongEdge::Compact1092,
            trim_solid_margins: false,
        },
    )
    .unwrap();
    assert_eq!(opt_compact.width, 1092);
    assert!(opt_compact.height > 700 && opt_compact.height < 750);

    let opt_orig = optimize_pbgra(
        1200,
        800,
        &mid,
        AiVisionPrefs {
            max_long_edge: AiMaxLongEdge::Original,
            trim_solid_margins: false,
        },
    )
    .unwrap();
    assert_eq!((opt_orig.width, opt_orig.height), (1200, 800));
}

#[test]
fn rejects_invalid_geometry_cleanly() {
    assert!(optimize_pbgra(0, 100, &[], AiVisionPrefs::default()).is_none());
    assert!(optimize_pbgra(100, 100, &[0u8; 16], AiVisionPrefs::default()).is_none());
}
