//! Screen-fixed panels must not vote down real page movement or erase document ink.
use super::*;

#[test]
fn scrolling_back_between_two_fixed_rails_advances_the_left_branch_viewport() {
    let cancel = AtomicBool::new(false);
    let sample = |left: i32, scroll: i32| {
        let mut pixels = Vec::new();
        for y in 0..240 {
            for x in left..left + 320 {
                let row = if (96..252).contains(&x) {
                    y + scroll
                } else {
                    y
                };
                pixels.extend_from_slice(&board_pixel(500 + x, 500 + row));
                pixels.push(255);
            }
        }
        Frame::new(320, 240, pixels.into()).unwrap()
    };
    for mode in [LongCaptureMode::Auto1D, LongCaptureMode::Panoramic2D] {
        let prefs = LongCapturePrefs {
            last_mode: mode,
            ..Default::default()
        };
        let mut passive =
            PanoramicSession::new(sample(0, 0), prefs.clone(), OutputTarget::Document).unwrap();
        assert_eq!(
            passive.append(sample(0, 60), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: 60 },
            "passive wheel before axis lock: {mode:?}"
        );
        let mut s = PanoramicSession::new(sample(96, 0), prefs, OutputTarget::Document).unwrap();
        for scroll in [60, 120, 180, 240, 300] {
            assert_eq!(
                s.append_on_axis(sample(96, scroll), (0, 0), Some(Axis::Vertical), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: scroll.into()
                }
            );
        }
        for left in [64, 32, 0] {
            assert_eq!(
                s.append_on_axis(sample(left, 300), (-32, 0), Some(Axis::Horizontal), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: i64::from(left - 96),
                    y: 300
                }
            );
        }
        // A real ticker inside that same middle column must still stay put.
        let mut animated = sample(0, 300).bytes().to_vec();
        let shifted = sample(0, 260);
        let card = 60 * 320 * 4..180 * 320 * 4;
        animated[card.clone()].copy_from_slice(&shifted.bytes()[card]);
        let paused = Frame::new(320, 240, animated.into()).unwrap();
        assert_eq!(
            s.append_on_axis(paused, (0, 0), Some(Axis::Vertical), &cancel)
                .unwrap(),
            SpatialAppend::Duplicate
        );
        assert_eq!((s.position(), s.frame_count()), ((-96, 300), 9));
        for scroll in [260, 201, 135, 75, 0] {
            assert_eq!(
                s.append_on_axis(sample(0, scroll), (0, 0), Some(Axis::Vertical), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: -96,
                    y: scroll.into()
                },
                "{mode:?} at {scroll}"
            );
            assert_eq!(
                s.preview_minimap(&cancel).unwrap().active_viewport,
                (-96, scroll.into(), 320, 240)
            );
        }
    }
}

#[test]
fn vertical_navigation_on_a_horizontal_branch_rejects_lateral_paint_and_keeps_holes() {
    let cancel = AtomicBool::new(false);
    let sample = |x, y| crop_world(500 + x, 500 + y, 160, 120);
    for mode in [LongCaptureMode::Panoramic2D, LongCaptureMode::Auto1D] {
        let prefs = LongCapturePrefs {
            last_mode: mode,
            crop_mode: PanoramicCropMode::FullEnvelopeTransparent,
            ..Default::default()
        };
        let mut s = PanoramicSession::new(sample(0, 0), prefs, OutputTarget::Document).unwrap();
        let path = [
            (0, 0),
            (0, 60),
            (0, 120),
            (0, 180),
            (0, 240),
            (0, 180),
            (0, 120),
            (85, 120),
            (170, 120),
            (170, 60),
            (170, 0),
            (170, -60),
            (170, 0),
            (170, 60),
            (170, 120),
            (170, 180),
            (170, 240),
        ];
        for (n, pair) in path.windows(2).enumerate() {
            let (x, y) = pair[1];
            let axis = if x == pair[0].0 {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            if pair[0] == (170, 120) {
                let late = s
                    .append_on_axis(sample(182, 120), (0, 0), Some(axis), &cancel)
                    .unwrap();
                assert!(
                    matches!(late, SpatialAppend::Rejected(_)),
                    "{mode:?}: {late:?}"
                );
                let late_pan = s
                    .append_on_axis(sample(182, 96), (0, -24), Some(axis), &cancel)
                    .unwrap();
                assert!(
                    matches!(late_pan, SpatialAppend::Rejected(_)),
                    "{mode:?}: {late_pan:?}"
                );
                // The wheel finally paints 36px while preparing a 24px crop
                // step. The combined 60px is a perfect but invalid match.
                let mixed = s
                    .append_on_axis(sample(170, 60), (0, -24), Some(axis), &cancel)
                    .unwrap();
                assert!(
                    matches!(mixed, SpatialAppend::Rejected(_)),
                    "{mode:?}: {mixed:?}"
                );
                assert_eq!((s.position(), s.frame_count()), ((170, 120), n + 1));
            }
            assert_eq!(
                s.append_on_axis(sample(x, y), (0, 0), Some(axis), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: x.into(),
                    y: y.into()
                }
            );
            assert_eq!(
                s.preview_minimap(&cancel).unwrap().active_viewport,
                (x.into(), y.into(), 160, 120)
            );
        }
        let out = s.compose(&cancel).unwrap();
        assert_eq!((out.x, out.y, out.width, out.height), (0, -60, 330, 420));
        for (i, px) in out.pixels.chunks_exact(4).enumerate() {
            let (x, y) = ((i % 330) as i32, (i / 330) as i32 - 60);
            if path
                .iter()
                .any(|&(u, v)| (0..160).contains(&(x - u)) && (0..120).contains(&(y - v)))
            {
                assert_eq!(&px[..3], board_pixel(500 + x, 500 + y));
                assert_eq!(px[3], 255);
            } else {
                assert_eq!(px[3], 0);
            }
        }
    }
}

fn panel_frame(x: i32, y: i32, rect: [u32; 4], solid: bool) -> Frame {
    let (w, h) = (320, 240);
    let [left, top, right, bottom] = rect;
    let mut pixels = crop_world(x, y, w, h).bytes().to_vec();
    for v in top..bottom {
        for u in left..right {
            let i = ((v * w + u) * 4) as usize;
            let rgb = if solid {
                [1, 250, 30]
            } else {
                board_pixel(1300 + u as i32, 2400 + v as i32)
            };
            pixels[i..i + 3].copy_from_slice(&rgb);
        }
    }
    Frame::new(w, h, pixels.into()).unwrap()
}

#[test]
fn large_fixed_panels_do_not_hide_the_first_scroll_or_leave_seams() {
    let cancel = AtomicBool::new(false);
    for (name, rect, dx, dy, steps, solid) in [
        ("dense center", [33, 46, 287, 194], 0, 37, 5, false),
        ("wide solid", [31, 54, 282, 182], 0, -19, 8, true),
        ("horizontal", [70, 13, 246, 223], -32, 0, 6, false),
        ("edge dock", [136, 32, 320, 204], 0, 27, 7, false),
        ("only two frames", [21, 76, 294, 143], 0, 72, 1, false),
    ] {
        let frame = |i| panel_frame(500 + dx * i, 500 + dy * i, rect, solid);
        let mut s =
            PanoramicSession::new(frame(0), Default::default(), OutputTarget::Document).unwrap();
        for i in 1..=steps {
            assert_eq!(
                s.append(frame(i), &cancel).unwrap(),
                SpatialAppend::Added {
                    x: (dx * i).into(),
                    y: (dy * i).into()
                },
                "{name}, step {i}"
            );
        }
        let image = s.compose(&cancel).unwrap();
        let expected = crop_world(
            500 + image.x as i32,
            500 + image.y as i32,
            image.width,
            image.height,
        );
        let mismatch = image
            .pixels
            .chunks_exact(4)
            .zip(expected.bytes().chunks_exact(4))
            .position(|(a, b)| a != b)
            .map(|i| (i % image.width as usize, i / image.width as usize));
        assert_eq!(mismatch, None, "{name}: residue in export");
        let map = s.preview_minimap(&cancel).unwrap();
        assert!(map.sticky_detected, "{name}");
        let (w, h) = (map.image.width, map.image.height);
        for (i, p) in map.image.pixels.chunks_exact(4).enumerate() {
            let x = (2 * (i as u32 % w) + 1) * image.width / (2 * w);
            let y = (2 * (i as u32 / w) + 1) * image.height / (2 * h);
            let j = ((y * image.width + x) * 4) as usize;
            assert_eq!(p, &expected.bytes()[j..j + 4], "{name}: preview {x},{y}");
        }
    }
}

#[test]
fn large_obstruction_does_not_turn_an_unrelated_page_into_a_duplicate_or_a_shift() {
    let rect = [16, 18, 305, 220];
    let mut s = PanoramicSession::new(
        panel_frame(0, 0, rect, false),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    let result = s
        .append(panel_frame(900, 760, rect, false), &AtomicBool::new(false))
        .unwrap();
    assert!(matches!(result, SpatialAppend::Rejected(_)), "{result:?}");
    assert_eq!((s.position(), s.frame_count()), ((0, 0), 1));
}

#[test]
fn only_visible_document_pixels_can_replace_a_large_panel() {
    let cancel = AtomicBool::new(false);
    let rect = [40, 48, 280, 192];
    let mut s = PanoramicSession::new(
        panel_frame(0, 0, rect, true),
        LongCapturePrefs {
            sticky_filter: false,
            ..Default::default()
        },
        OutputTarget::Document,
    )
    .unwrap();
    assert_eq!(
        s.append(panel_frame(0, 24, rect, true), &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 24 }
    );
    let sample = |image: &SpatialComposite, y: u32| -> [u8; 3] {
        let i = ((y * image.width + 160) * 4) as usize;
        image.pixels[i..i + 3].try_into().unwrap()
    };
    let original = s.compose(&cancel).unwrap();
    assert_eq!(sample(&original, 55), [1, 250, 30]);
    s.set_sticky_enabled(true);
    let (filtered, missing) = s
        .raster(&cancel)
        .unwrap()
        .compose_with_missing(&cancel)
        .unwrap();
    assert!(missing > 0);
    assert_eq!(sample(&filtered, 55), board_pixel(160, 55), "exposed");
    assert_eq!(sample(&filtered, 120), [1, 250, 30], "never exposed");
    let map = s.preview_minimap(&cancel).unwrap();
    assert!(map.exposure.active_pending > 0 && map.coverage_pct < 100 && !map.has_holes);
    assert!(map.image.pixels.chunks_exact(4).all(|p| p[3] == 255));
    for y in [48, 72, 96, 120, 144, 168] {
        assert_eq!(
            s.append(panel_frame(0, y, rect, true), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    let map = s.preview_minimap(&cancel).unwrap();
    assert_eq!((map.coverage_pct, map.exposure.pending), (100, 0));
    assert_eq!(
        s.raster(&cancel)
            .unwrap()
            .compose_with_missing(&cancel)
            .unwrap()
            .1,
        0
    );
    assert_eq!(
        sample(&s.compose(&cancel).unwrap(), 120),
        board_pixel(160, 120)
    );
}

#[test]
fn a_small_scrolling_widget_on_a_still_page_must_not_move_the_canvas() {
    let cancel = AtomicBool::new(false);
    // The only moving pixels belong to a small widget, not the surrounding document.
    let frame = |dy: i32| {
        let mut pixels = crop_world(0, 0, 320, 240).bytes().to_vec();
        for y in 98..142 {
            for x in 134..186 {
                let i = ((y * 320 + x) * 4) as usize;
                pixels[i..i + 3].copy_from_slice(&board_pixel(700 + x, 800 + y + dy));
            }
        }
        Frame::new(320, 240, pixels.into()).unwrap()
    };
    let mut s =
        PanoramicSession::new(frame(0), Default::default(), OutputTarget::Document).unwrap();
    let result = s.append(frame(9), &cancel).unwrap();
    assert!(!matches!(result, SpatialAppend::Added { .. }), "{result:?}");
    assert_eq!((s.position(), s.frame_count()), ((0, 0), 1));
}

#[test]
fn a_full_height_fixed_sidebar_cannot_outvote_scrolling_text() {
    let frame = |dy: u32| {
        let mut pixels = vec![255; 640 * 480 * 4];
        for y in 0..480 {
            let row = y + dy;
            for x in 0..640 {
                let i = ((y * 640 + x) * 4) as usize;
                if x >= 250 {
                    pixels[i..i + 3].copy_from_slice(&board_pixel(x as i32, y as i32));
                } else if row % 21 < 10
                    && x > 16
                    && x < 130 + (row / 21 * 29) % 100
                    && (x * 31 + row * 17) % 71 < 21
                {
                    pixels[i..i + 3].fill(32);
                }
            }
        }
        Frame::new(640, 480, pixels.into()).unwrap()
    };
    let mut s =
        PanoramicSession::new(frame(0), Default::default(), OutputTarget::Document).unwrap();
    for dy in [47, 94, 141] {
        assert_eq!(
            s.append(frame(dy), &AtomicBool::new(false)).unwrap(),
            SpatialAppend::Added { x: 0, y: dy.into() }
        );
    }
}

#[test]
fn panoramic_real_size_registration_and_filtering() {
    let frames = [0, 83, 166].map(|y| crop_world(0, y, 1280, 720));
    let cancel = AtomicBool::new(false);
    let mut times = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let mut s = PanoramicSession::new(
            frames[0].clone(),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        for f in &frames[1..] {
            assert!(matches!(
                s.append(f.clone(), &cancel).unwrap(),
                SpatialAppend::Added { .. }
            ));
        }
        times.push(start.elapsed());
        assert_eq!(s.position(), (0, 166));
    }
    times.sort_unstable();
    eprintln!("1280x720 3-frame registration median: {:?}", times[2]);
}

// The list scrolls with the article first, then docks. Its last few lines
// straddle the viewport edge, so ordinary first/last-frame backfill repeats ink.
#[test]
fn docked_list_keeps_each_visible_row_once_without_erasing_the_article() {
    const W: u32 = 480;
    const H: u32 = 320;
    let cancel = AtomicBool::new(false);
    for (name, bg, dock, left) in [
        ("light", 255, 76, false),
        ("dark", 21, 0, true),
        ("between steps", 255, 56, false),
        ("moving column", 255, 400, false),
    ] {
        let image = |offset: u32, height: u32, sticky: bool| {
            let mut bytes = vec![255; (height * W * 4) as usize];
            for y in 0..height {
                for col in 0..W {
                    let x = if left { W - 1 - col } else { col };
                    let i = ((y * W + x) * 4) as usize;
                    let row = y + if sticky { offset.min(dock) } else { offset };
                    let color = if col < 301 {
                        board_pixel(col as i32, (y + offset) as i32)
                    } else if col >= 338 && row < dock && (row + col) % 7 < 3 {
                        [73, 124, 181]
                    } else if col >= 338
                        && row >= dock
                        && row < dock + H
                        && (row - dock) % 21 < 10
                        && col < 400 + row / 21 % 7 * 11
                        && (row * 31 + col * 17) % 23 < 12
                    {
                        [150, 90, 30]
                    } else {
                        [bg; 3]
                    };
                    bytes[i..i + 3].copy_from_slice(&color);
                }
            }
            Frame::new(W, height, bytes.into()).unwrap()
        };
        let mut session = PanoramicSession::new(
            image(0, H, true),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        for dy in [38, 76, 89, 132, 201, 289, 243, 310] {
            assert_eq!(
                session.append(image(dy, H, true), &cancel).unwrap(),
                SpatialAppend::Added { x: 0, y: dy.into() },
                "{name} {dy}"
            );
        }
        let out = session.compose(&cancel).unwrap();
        let expected = image(0, H + 310, false);
        let mismatch = out
            .pixels
            .chunks_exact(4)
            .zip(expected.bytes().chunks_exact(4))
            .position(|(a, b)| a != b)
            .map(|i| (i % W as usize, i / W as usize));
        assert_eq!(
            mismatch, None,
            "{name}: duplicate, missing line or damaged body"
        );
        let map = session.preview_minimap(&cancel).unwrap().image;
        for (i, p) in map.pixels.chunks_exact(4).enumerate() {
            let x = (2 * (i as u32 % map.width) + 1) * W / (2 * map.width);
            let y = (2 * (i as u32 / map.width) + 1) * out.height / (2 * map.height);
            let j = ((y * W + x) * 4) as usize;
            assert_eq!(p, &expected.bytes()[j..j + 4], "{name}: preview {x},{y}");
        }
        session.set_sticky_enabled(false);
        let unfiltered = session.compose(&cancel).unwrap();
        assert_eq!(
            &*unfiltered.pixels == expected.bytes(),
            dock > 310,
            "{name}: moving content must be preserved"
        );
        if dock == 0 {
            let first = image(89, H, true);
            let mut upward =
                PanoramicSession::new(first.clone(), Default::default(), OutputTarget::Document)
                    .unwrap();
            let top = image(0, H, true);
            assert_eq!(
                upward.append(top.clone(), &cancel).unwrap(),
                SpatialAppend::Added { x: 0, y: -89 }
            );
            let out = upward.compose(&cancel).unwrap();
            let stride = W as usize * 4;
            assert_eq!((out.y, out.height), (-89, H + 89));
            assert_eq!(
                &out.pixels[89 * stride..],
                first.bytes(),
                "preserve the original list on upward sweeps"
            );
            for row in 0..89 {
                let i = row * stride;
                let split = i + (W as usize - 338) * 4;
                assert!(out.pixels[i..split]
                    .chunks_exact(4)
                    .all(|p| p == [bg, bg, bg, 255]));
                assert_eq!(
                    &out.pixels[split..i + stride],
                    &top.bytes()[split..i + stride]
                );
            }
        }
    }
}
