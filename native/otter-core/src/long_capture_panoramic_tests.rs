//! Benchmark tests for true 2D snake-loop panoramic stitching, loop-closure anti-drift,
//! repetitive-stripe rejection, sticky/FAB Keep-Ends composition, and 3-state finish crop modes.
use super::*;
use crate::long_capture::panoramic_compose::{compose_panoramic, render_minimap};
#[path = "long_capture_carousel_tests.rs"]
mod carousel;
#[path = "long_capture_pipeline_tests.rs"]
mod pipeline;

#[path = "long_capture_chrome_tests.rs"]
mod chrome;
#[path = "long_capture_panel_tests.rs"]
mod panels;

fn board_pixel(wx: i32, wy: i32) -> [u8; 3] {
    // Rich non-periodic deterministic world texture so matches are globally unambiguous.
    let hx = wx.wrapping_mul(73856093) ^ wy.wrapping_mul(19349663);
    let cell_x = wx / 16;
    let cell_y = wy / 16;
    let ch = cell_x.wrapping_mul(37) ^ cell_y.wrapping_mul(91) ^ ((cell_x + cell_y) * 13);
    let b = ((ch & 0x7F) as u8)
        .wrapping_add(((hx >> 3) & 0x3F) as u8)
        .wrapping_add(40);
    let g = (((ch >> 2) & 0x7F) as u8)
        .wrapping_add(((wx * 5 + wy * 3) & 0x3F) as u8)
        .wrapping_add(30);
    let r = (((ch >> 4) & 0x7F) as u8)
        .wrapping_add(((wx * 7 - wy * 11) & 0x3F) as u8)
        .wrapping_add(35);
    [b, g, r]
}

fn crop_world(ox: i32, oy: i32, w: u32, h: u32) -> Frame {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let [b, g, r] = board_pixel(ox + x as i32, oy + y as i32);
            px.extend_from_slice(&[b, g, r, 255]);
        }
    }
    Frame::new(w, h, px.into()).unwrap()
}

#[test]
fn long_capture_diagonal_registration_survives_repaint_without_exact_pixels() {
    let cancel = AtomicBool::new(false);
    let (w, h) = (512, 360);
    for (dx, dy, noise) in [(231, -157, false), (-173, 109, true)] {
        let first = crop_world(500, 500, w, h);
        let mut pixels = crop_world(500 + dx, 500 + dy, w, h).bytes().to_vec();
        for (i, px) in pixels.chunks_exact_mut(4).enumerate() {
            // A subtle repaint changes every patch but the layout is unchanged.
            let delta = if noise {
                1 + ((i.wrapping_mul(7919) ^ (i >> 4)) % 5) as u8
            } else {
                3
            };
            for c in &mut px[..3] {
                *c += delta;
            }
        }
        let mut session = PanoramicSession::new(
            first,
            LongCapturePrefs {
                last_mode: LongCaptureMode::Panoramic2D,
                ..Default::default()
            },
            OutputTarget::Document,
        )
        .unwrap();
        let result = session
            .append(Frame::new(w, h, pixels.into()).unwrap(), &cancel)
            .unwrap();
        assert_eq!(
            result,
            SpatialAppend::Added {
                x: dx.into(),
                y: dy.into()
            },
            "repaint {dx},{dy}"
        );
    }
}

#[test]
fn long_capture_real_size_text_and_ambiguous_repeated_lines() {
    let cancel = AtomicBool::new(false);
    let page = |offset: u32, repeat: bool| {
        let (w, h) = (1920u32, 1080u32);
        let mut pixels = vec![255; (w * h * 4) as usize];
        for y in 0..h {
            let row = y + offset;
            if row % 27 >= 13 {
                continue;
            }
            let n = if repeat { 1 } else { row / 27 };
            for x in 160..(1160 + n * 37 % 500) {
                if (x / 8 * 17 + n * 73 + x % 8 * 31 + row % 27 * 19) % 101 < 24 {
                    let i = ((y * w + x) * 4) as usize;
                    pixels[i..i + 3].fill(32);
                }
            }
        }
        Frame::new(w, h, pixels.into()).unwrap()
    };
    for repeat in [false, true] {
        let mut session =
            PanoramicSession::new(page(0, repeat), Default::default(), OutputTarget::Document)
                .unwrap();
        let next = page(173, repeat);
        let now = std::time::Instant::now();
        let got = session.append(next, &cancel).unwrap();
        eprintln!("1920x1080 repeat={repeat}: {:?}, {got:?}", now.elapsed());
        if repeat {
            assert!(matches!(got, SpatialAppend::Rejected(_)));
            assert_eq!(session.frame_count(), 1);
        } else {
            assert_eq!(got, SpatialAppend::Added { x: 0, y: 173 });
        }
    }
}

#[test]
fn thin_document_rows_between_sampling_lines_are_not_a_stationary_page() {
    let cancel = AtomicBool::new(false);
    for horizontal in [false, true] {
        let page = |offset: i32| {
            let (w, h) = if horizontal { (597, 320) } else { (320, 597) };
            let mut pixels = vec![255; (w * h * 4) as usize];
            for line in 0..597 {
                let row = line + offset;
                if row % 10 != 4 {
                    continue;
                }
                for col in 28..290 {
                    let (x, y) = if horizontal { (line, col) } else { (col, line) };
                    let i = ((y * w + x) * 4) as usize;
                    pixels[i..i + 3].copy_from_slice(&board_pixel(col, row));
                }
            }
            Frame::new(w as u32, h as u32, pixels.into()).unwrap()
        };
        let mut s =
            PanoramicSession::new(page(0), Default::default(), OutputTarget::Document).unwrap();
        for d in [74, 0] {
            let (x, y) = if horizontal { (d, 0) } else { (0, d) };
            assert_eq!(
                s.append(page(d), &cancel).unwrap(),
                SpatialAppend::Added {
                    x: x.into(),
                    y: y.into()
                },
                "horizontal={horizontal}"
            );
        }
    }
}

#[test]
fn smooth_scroll_does_not_retain_every_redundant_full_viewport() {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        crop_world(0, 0, 320, 210),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for y in (7..=210).step_by(7) {
        assert_eq!(
            s.append(crop_world(0, y, 320, 210), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    assert!(
        s.input_total <= 10 * 320 * 210,
        "retained {} pixels",
        s.input_total
    );
    assert_eq!(s.frame_count(), 31);
    assert_eq!(s.preview_minimap(&cancel).unwrap().frame_count, 31);
    assert_eq!(
        &s.compose(&cancel).unwrap().pixels[..],
        crop_world(0, 0, 320, 420).bytes()
    );
}

#[test]
fn physical_steps_across_blank_space_advance_only_the_viewfinder() {
    let cancel = AtomicBool::new(false);
    let blank = || Frame::new(96, 64, vec![255; 96 * 64 * 4].into()).unwrap();
    let mut s = PanoramicSession::new(blank(), Default::default(), OutputTarget::Document).unwrap();
    assert_eq!(
        s.append(blank(), &cancel).unwrap(),
        SpatialAppend::Duplicate
    );
    for (step, x) in [(-8, -8), (19, 11), (-3, 8)] {
        assert_eq!(
            s.append_at(blank(), (step, 0), &cancel).unwrap(),
            SpatialAppend::Added { x, y: 0 }
        );
        assert_eq!(
            s.preview_minimap(&cancel).unwrap().active_viewport,
            (x, 0, 96, 64)
        );
        assert_eq!(s.detected_axis(), None);
    }
    let image = s.compose(&cancel).unwrap();
    assert_eq!((image.x, image.width, image.height), (-8, 115, 64));
    assert!(image.pixels.iter().all(|&c| c == 255));
}

#[test]
fn long_capture_viewfinder_does_not_override_lock_or_commit_a_bad_step() {
    let cancel = AtomicBool::new(false);
    let mut session = PanoramicSession::new(
        crop_world(500, 500, 160, 120),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    session
        .append(crop_world(500, 532, 160, 120), &cancel)
        .unwrap();
    assert_eq!(
        session
            .append_at(crop_world(513, 532, 160, 120), (13, 0), &cancel)
            .unwrap(),
        SpatialAppend::Added { x: 13, y: 32 }
    );
    assert_eq!(session.detected_axis(), Some(Axis::Vertical));
    assert!(matches!(
        session
            .append_at(crop_world(530, 532, 160, 120), (13, 0), &cancel)
            .unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert_eq!(session.position(), (13, 32));
}

#[test]
fn long_capture_turns_and_retraces_odd_pixel_offsets_with_default_sticky() {
    let cancel = AtomicBool::new(false);
    let frame = |x, y| crop_world(500 + x, 500 + y, 212, 164);
    let mut session = PanoramicSession::new(
        frame(0, 0),
        LongCapturePrefs::default(),
        OutputTarget::Document,
    )
    .unwrap();
    assert!(matches!(
        session.append(frame(7, 39), &cancel).unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert_eq!(session.position(), (0, 0));
    assert_eq!(
        session.append(frame(0, 53), &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 53 }
    );
    session.set_mode(LongCaptureMode::Panoramic2D);
    for (x, y) in [(99, 53), (112, -10), (31, -51), (-15, 17), (0, 0)] {
        assert_eq!(
            session.append(frame(x, y), &cancel).unwrap(),
            SpatialAppend::Added {
                x: x.into(),
                y: y.into()
            }
        );
    }
    let map = session.preview_minimap(&cancel).unwrap();
    assert!(map.loop_closed && map.has_holes);
    assert_eq!(map.envelope_size, (339, 268));
    assert_eq!(map.active_viewport, (0, 0, 212, 164));
    let out = session.compose(&cancel).unwrap();
    assert_eq!(
        &out.pixels[..],
        crop_world(
            500 + out.x as i32,
            500 + out.y as i32,
            out.width,
            out.height
        )
        .bytes()
    );
}

#[test]
fn long_capture_ambiguous_loop_never_snaps_to_first_equal_candidate() {
    let flat = Frame::new(80, 80, [125, 125, 125, 255].repeat(80 * 80).into()).unwrap();
    let item = || SpatialFrame {
        frame: flat.clone(),
        x: 0,
        y: 0,
    };
    assert_eq!(
        local_anchor_resnap(
            &[item(), item(), item()],
            &flat,
            (0, 0),
            None,
            &AtomicBool::new(false)
        )
        .unwrap(),
        None
    );
}

#[test]
fn automatic_axis_rejects_diagonal_without_advancing_the_anchor() {
    let mut session = PanoramicSession::new(
        crop_world(0, 0, 128, 96),
        LongCapturePrefs::default(),
        OutputTarget::Capture,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        session
            .append(crop_world(24, 24, 128, 96), &cancel)
            .unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert!(matches!(
        session.append(crop_world(0, 32, 128, 96), &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 32 }
    ));
}

#[test]
fn snake_loop_2x3_registers_zero_drift_and_rejects_uniform_strip() {
    let (vw, vh) = (128u32, 96u32);
    let prefs = LongCapturePrefs {
        last_mode: LongCaptureMode::Panoramic2D,
        sticky_filter: false,
        crop_mode: PanoramicCropMode::MaxCompleteRect,
    };
    let cancel = AtomicBool::new(false);
    let mut sess =
        PanoramicSession::new(crop_world(0, 0, vw, vh), prefs, OutputTarget::Capture).unwrap();

    // 2x3 snake path with generous overlap (dx=±56, dy=40):
    // (0,0) -> (56,0) -> (112,0) -> (112,40) -> (56,40) -> (0,40) -> (0,0 loop close!)
    let path = [(56, 0), (112, 0), (112, 40), (56, 40), (0, 40), (0, 0)];
    for &(tx, ty) in &path {
        let res = sess.append(crop_world(tx, ty, vw, vh), &cancel).unwrap();
        match res {
            SpatialAppend::Added { x, y } => {
                assert_eq!(
                    (x, y),
                    (i64::from(tx), i64::from(ty)),
                    "expected 0px 2D drift at ({tx},{ty})"
                );
            }
            other => panic!("unexpected append result at ({tx},{ty}): {other:?}"),
        }
    }
    assert!(
        sess.loop_closed_last(),
        "returning to (0,0) should trigger anchor loop-closure"
    );

    // Repetitive pure-color/stripe frame must be rejected cleanly.
    let mut stripe = Vec::with_capacity((vw * vh * 4) as usize);
    for y in 0..vh {
        let v = if (y / 8) % 2 == 0 { 100u8 } else { 110u8 };
        for _ in 0..vw {
            stripe.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let rejected = sess
        .append(Frame::new(vw, vh, stripe.into()).unwrap(), &cancel)
        .unwrap();
    assert!(matches!(rejected, SpatialAppend::Rejected(_)));
}

#[test]
fn overlap_feathers_small_exposure_changes_but_not_moving_text() {
    let frame = |x, v| SpatialFrame {
        x,
        y: 0,
        frame: Frame::new(64, 64, [v, v, v, 255].repeat(64 * 64).into()).unwrap(),
    };
    for (next, expected) in [
        (110, [100, 102, 104, 106, 108, 110]),
        (220, [100, 100, 100, 100, 100, 220]),
    ] {
        let image = compose_panoramic(
            &[frame(0, 100), frame(32, next)],
            &StickyMask::empty(),
            PanoramicCropMode::FullEnvelopeTransparent,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            [59, 60, 61, 62, 63, 64].map(|x| image.pixels[(32 * 96 + x) * 4]),
            expected
        );
        let reverse = compose_panoramic(
            &[frame(32, 100), frame(0, next)],
            &StickyMask::empty(),
            PanoramicCropMode::FullEnvelopeTransparent,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            [36, 35, 34, 33, 32, 31].map(|x| reverse.pixels[(32 * 96 + x) * 4]),
            expected
        );
    }
}
#[test]
fn three_state_finish_crop_modes_produce_exact_hole_pixels() {
    let cancel = AtomicBool::new(false);
    // L-shape coverage: frame A at (0,0) 64x64, frame B at (32,32) 64x64 -> envelope 96x96 with holes!
    let fa = SpatialFrame {
        frame: Frame::new(64, 64, [10u8, 20, 30, 255].repeat(64 * 64).into()).unwrap(),
        x: 0,
        y: 0,
    };
    let fb = SpatialFrame {
        frame: Frame::new(64, 64, [10u8, 20, 30, 255].repeat(64 * 64).into()).unwrap(),
        x: 32,
        y: 32,
    };
    let frames = [fa, fb];
    let empty = StickyMask::empty();

    let max_rect =
        compose_panoramic(&frames, &empty, PanoramicCropMode::MaxCompleteRect, &cancel).unwrap();
    assert_eq!((max_rect.width, max_rect.height), (64, 64));
    assert!(max_rect.pixels.chunks_exact(4).all(|p| p[3] == 255));

    let transparent = compose_panoramic(
        &frames,
        &empty,
        PanoramicCropMode::FullEnvelopeTransparent,
        &cancel,
    )
    .unwrap();
    assert_eq!((transparent.width, transparent.height), (96, 96));
    let hole = (0 * 96 + 90) * 4;
    assert_eq!(&transparent.pixels[hole..hole + 4], &[0, 0, 0, 0]);

    let filled = compose_panoramic(
        &frames,
        &empty,
        PanoramicCropMode::FullEnvelopeBackgroundFill,
        &cancel,
    )
    .unwrap();
    assert_eq!((filled.width, filled.height), (96, 96));
    assert_eq!(&filled.pixels[hole..hole + 4], &[10, 20, 30, 255]);
}

#[test]
fn sticky_keep_ends_and_fab_backfill_erase_floating_button_and_keep_bars_once() {
    let (w, h) = (128u32, 160u32);
    let make = |sy: i32| {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let [mut b, mut g, mut r] = board_pixel(x as i32, y as i32 + sy);
                if y < 16 {
                    [b, g, r] = [40, 40, 180]; // Top sticky bar
                } else if y >= h - 16 {
                    [b, g, r] = [40, 180, 40]; // Bottom sticky bar
                }
                if (104..120).contains(&x) && (120..136).contains(&y) {
                    [b, g, r] = [56, 255, 217]; // Floating FAB
                }
                let off = ((y * w + x) * 4) as usize;
                px[off..off + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        Frame::new(w, h, px.into()).unwrap()
    };
    let frames = [
        SpatialFrame {
            frame: make(0),
            x: 0,
            y: 0,
        },
        SpatialFrame {
            frame: make(48),
            x: 0,
            y: 48,
        },
        SpatialFrame {
            frame: make(96),
            x: 0,
            y: 96,
        },
    ];
    let frefs: Vec<&Frame> = frames.iter().map(|s| &s.frame).collect();
    let cancel = AtomicBool::new(false);
    let mask = super::super::sticky::analyze_temporal_stability(
        &frefs,
        &[(0, 48), (0, 48)],
        super::super::sticky::StickyConfig::default(),
        &cancel,
    )
    .unwrap();
    let out =
        compose_panoramic(&frames, &mask, PanoramicCropMode::MaxCompleteRect, &cancel).unwrap();
    assert_eq!(out.width, w);
    assert_eq!(out.height, h + 96);

    // Top bar appears strictly at y=0, NOT repeated at y=48 or y=96.
    let at = |x: u32, y: u32| -> &[u8] {
        let i = ((y * out.width + x) * 4) as usize;
        &out.pixels[i..i + 4]
    };
    assert!(
        mask.bands.top >= 16,
        "top band should detect 16px bar: {:?}",
        mask.bands
    );
    assert!(
        mask.bands.bottom >= 16,
        "bottom band should detect 16px bar: {:?}",
        mask.bands
    );
    assert!(mask.is_fab_pixel(112, 128), "FAB pixel must be detected");
    assert_eq!(&at(64, 4)[..3], &[40, 40, 180]);
    assert_ne!(&at(64, 52)[..3], &[40, 40, 180]);
    assert_ne!(&at(64, 100)[..3], &[40, 40, 180]);

    // Bottom bar appears strictly at final bottom edge.
    assert_eq!(&at(64, out.height - 4)[..3], &[40, 180, 40]);
    assert_ne!(&at(64, h - 4)[..3], &[40, 180, 40]);

    // Floating FAB at (112, 128) in frame 0 is erased and backfilled with world pixels from frame 1!
    // At global (112, 128) (frame 1 local y = 128 - 48 = 80), world pixel equals board_pixel(112, 128).
    let expected = board_pixel(112, 128);
    assert_eq!(&at(112, 128)[..3], &expected);
}
