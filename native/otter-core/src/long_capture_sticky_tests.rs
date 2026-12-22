//! Synthetic webpage benchmark tests for translucent frosted sticky bars,
//! blinking-cursor footers, and floating corner FAB detection.
use super::*;

#[test]
fn interior_controls_are_removed_from_preview_and_export_but_document_badges_survive() {
    use crate::long_capture::{OutputTarget, PanoramicSession, SpatialAppend};
    const INK: [u8; 4] = [251, 4, 243, 255];
    let cancel = AtomicBool::new(false);
    let page = |ox: u32, oy: u32, w: u32, h: u32, floating: bool| {
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x + ox, y + oy);
                let badge = |x: u32, y: u32| (95..119).contains(&x) && (77..96).contains(&y);
                let p = if (floating && badge(x, y)) || badge(u.saturating_sub(47), v) {
                    INK
                } else {
                    [
                        ((u * 47 + v * 59) % 233) as u8,
                        (u ^ v) as u8,
                        (u * v) as u8,
                        255,
                    ]
                };
                pixels.extend_from_slice(&p);
            }
        }
        Frame::new(w, h, pixels.into()).unwrap()
    };
    for (dx, dy) in [(33, 0), (0, 29)] {
        let mut s = PanoramicSession::new(
            page(0, 0, 240, 192, true),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        for i in 1..5 {
            let (x, y) = (dx * i, dy * i);
            assert_eq!(
                s.append(page(x, y, 240, 192, true), &cancel).unwrap(),
                SpatialAppend::Added {
                    x: x.into(),
                    y: y.into()
                }
            );
        }
        let result = s.compose(&cancel).unwrap();
        let expected = page(0, 0, 240 + dx * 4, 192 + dy * 4, false);
        let mismatch = result
            .pixels
            .chunks_exact(4)
            .zip(expected.bytes().chunks_exact(4))
            .position(|(a, b)| a != b);
        assert_eq!(mismatch, None, "changed document at {dx},{dy}");
        let map = s.preview_minimap(&cancel).unwrap();
        for (i, p) in map.image.pixels.chunks_exact(4).enumerate() {
            let (w, h) = (map.image.width, map.image.height);
            let x = (2 * (i as u32 % w) + 1) * result.width / (2 * w);
            let y = (2 * (i as u32 / w) + 1) * result.height / (2 * h);
            let j = ((y * result.width + x) * 4) as usize;
            assert_eq!(p, &expected.bytes()[j..j + 4], "preview {x},{y}");
        }
        s.set_sticky_enabled(false);
        let original = s.compose(&cancel).unwrap();
        let j = ((80 * result.width + 96) * 4) as usize;
        assert_eq!(&original.pixels[j..j + 4], &INK);
    }
}

#[test]
fn small_scroll_steps_remove_a_solid_control_larger_than_the_total_motion() {
    use crate::long_capture::{OutputTarget, PanoramicSession, SpatialAppend};
    let cancel = AtomicBool::new(false);
    let page = |offset: u32| {
        let mut pixels = vec![255; 320 * 224 * 4];
        for y in 0..224 {
            for x in 0..180 {
                let i = ((y * 320 + x) * 4) as usize;
                if x < 90 {
                    let v = y + offset;
                    pixels[i..i + 3].copy_from_slice(&[
                        (x ^ v) as u8,
                        (x * v) as u8,
                        (v * 37) as u8,
                    ]);
                } else if x >= 140 && (82..126).contains(&y) {
                    pixels[i..i + 3].copy_from_slice(&[180, 90, 10]);
                }
            }
        }
        Frame::new(320, 224, pixels.into()).unwrap()
    };
    let mut s = PanoramicSession::new(page(0), Default::default(), OutputTarget::Document).unwrap();
    for y in [4, 8] {
        assert_eq!(
            s.append(page(y), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    let out = s.compose(&cancel).unwrap();
    for (y, row) in out.pixels.chunks_exact(320 * 4).enumerate() {
        assert!(
            row[90 * 4..].iter().all(|&p| p == 255),
            "residue at row {y}"
        );
    }
}

// Thin forum timeline in whitespace inside the viewport, not a window scrollbar.
fn forum(scroll: u32, bg: u8, floating: bool) -> Frame {
    let mut bytes = Vec::new();
    for y in 0..180u32 {
        for x in 0..320u32 {
            let row = scroll + y;
            let t = if floating { y } else { row };
            let thumb = if floating { 40 + scroll / 7 } else { 96 };
            let c = if x < 230 || x >= 305 {
                [
                    ((x * 23 + row * 13) % 251) as u8,
                    (row ^ x) as u8,
                    (x * row) as u8,
                ]
            } else if (291..295).contains(&x) && (row < 9 || row >= 325) {
                // A tiny article mark outside the overlap in the first/last frame.
                [70, 80, 90]
            } else if (247..255).contains(&x) && (thumb..thumb + 21).contains(&t) {
                if bg == 255 {
                    [255, 228, 175]
                } else {
                    [236, 182, 105]
                }
            } else if x == 250 && t < 155 {
                if bg == 255 {
                    [255, 240, 209]
                } else {
                    [bg, bg, bg.abs_diff(21)]
                }
            } else if x == 243 && (109..158).contains(&t) {
                // The outer button rim overlaps itself for a short scroll.
                [222; 3]
            } else if ((259..284).contains(&x) && (thumb + 2..thumb + 9).contains(&t) && x % 3 == 0)
                || ((245..279).contains(&x) && (164..170).contains(&t))
            {
                [121; 3]
            } else {
                [bg; 3]
            };
            bytes.extend_from_slice(&c);
            bytes.push(255);
        }
    }
    Frame::new(320, 180, bytes.into()).unwrap()
}

#[test]
fn forum_progress_and_dates_disappear_but_article_and_scrolling_diagram_survive() {
    use crate::long_capture::{OutputTarget, PanoramicSession, SpatialAppend};
    let cancel = AtomicBool::new(false);
    for (bg, floating) in [(255, true), (22, true), (255, false)] {
        let first = forum(0, bg, floating);
        let mut session =
            PanoramicSession::new(first.clone(), Default::default(), OutputTarget::Document)
                .unwrap();
        for scroll in [31, 62, 93, 124, 155] {
            assert_eq!(
                session
                    .append(forum(scroll, bg, floating), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: scroll.into()
                }
            );
        }
        let image = session.compose(&cancel).unwrap();
        assert_eq!((image.width, image.height), (320, 335));
        let last = forum(155, bg, floating);
        for (i, p) in image.pixels.chunks_exact(4).enumerate() {
            let (x, y) = (i % 320, i / 320);
            let expected = if y < 180 {
                &first.bytes()[4 * i..4 * i + 4]
            } else {
                let j = 4 * (i - 155 * 320);
                &last.bytes()[j..j + 4]
            };
            if floating && (230..291).contains(&x) {
                assert_eq!(p, [bg, bg, bg, 255], "residue {x},{y}");
            } else {
                assert_eq!(p, expected, "changed document pixel {x},{y}");
            }
        }
        if floating {
            let mm = session.preview_minimap(&cancel).unwrap();
            for row in mm.image.pixels.chunks_exact(mm.image.width as usize * 4) {
                let col = mm.image.width as usize * 250 / 320;
                assert_eq!(&row[4 * col..4 * col + 4], &[bg, bg, bg, 255]);
            }
            session.set_sticky_enabled(false);
            let original = session.compose(&cancel).unwrap();
            let i = (45 * 320 + 250) * 4;
            assert_eq!(&original.pixels[i..i + 4], &first.bytes()[i..i + 4]);
        }
    }
}

fn synth_webpage(scroll_y: i32, blink_on: bool) -> Frame {
    let (w, h) = (160u32, 240u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let wy = y as i32 + scroll_y;
        for x in 0..w {
            // Varied patterned article body so motion is unambiguous across rows/cols.
            let stripe = ((wy / 16) % 2) as u8;
            let checker = (((x as i32 / 12) + (wy / 12)) % 3) as u8;
            let mut b = 40 + stripe * 70 + checker * 35;
            let mut g = 60 + ((wy * 3) & 0x5F) as u8;
            let mut r = 80 + (((x as i32 * 5 + wy * 7) & 0x7F) as u8);

            // Top translucent frosted navbar (height 24) with 20% underlying bleed.
            if y < 24 {
                b = (0.8 * 32.0 + 0.2 * b as f32) as u8;
                g = (0.8 * 36.0 + 0.2 * g as f32) as u8;
                r = (0.8 * 44.0 + 0.2 * r as f32) as u8;
                if y == 12 && x > 10 && x < 120 {
                    b = 240;
                    g = 240;
                    r = 240;
                }
            }
            // Bottom sticky bar (height 24) with blinking text cursor at x=18..20.
            if y >= h - 24 {
                b = 28;
                g = 30;
                r = 36;
                if y == h - 12 && x > 30 && x < 110 {
                    b = 220;
                    g = 220;
                    r = 220;
                }
                if blink_on && (18..20).contains(&x) && (h - 18..h - 6).contains(&y) {
                    b = 56;
                    g = 255;
                    r = 217;
                }
            }
            // Floating circular FAB near bottom-right above footer (center 138, 188, radius 10).
            let dx = x as f32 - 138.0;
            let dy = y as f32 - 188.0;
            if dx * dx + dy * dy <= 10.0 * 10.0 {
                b = 56;
                g = 255;
                r = 217;
            }
            let off = ((y * w + x) * 4) as usize;
            px[off] = b;
            px[off + 1] = g;
            px[off + 2] = r;
            px[off + 3] = 255;
        }
    }
    Frame::new(w, h, px.into()).unwrap()
}

#[test]
fn a_physical_pan_retires_old_screen_masks_without_repeating_prior_footers() {
    use crate::long_capture::{OutputTarget, PanoramicSession, SpatialAppend};
    let cancel = AtomicBool::new(false);
    let mut session = PanoramicSession::new(
        synth_webpage(0, false),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for y in [41, 82] {
        assert_eq!(
            session.append(synth_webpage(y, false), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    let old = session.compose(&cancel).unwrap();
    assert!(session
        .sticky_mask()
        .is_excluded_for_alignment(40, 230, 160, 240));
    let mut moved = synth_webpage(82, false).bytes().to_vec();
    for row in moved.chunks_exact_mut(160 * 4) {
        row.copy_within(24 * 4.., 0);
        row[136 * 4..].fill(255);
    }
    assert_eq!(
        session
            .append_at(
                Frame::new(160, 240, moved.into()).unwrap(),
                (24, 0),
                &cancel
            )
            .unwrap(),
        SpatialAppend::Added { x: 24, y: 82 }
    );
    assert!(!session
        .sticky_mask()
        .is_excluded_for_alignment(40, 230, 160, 240));
    let current = session.compose(&cancel).unwrap();
    for (y, (before, after)) in old
        .pixels
        .chunks_exact(160 * 4)
        .zip(current.pixels.chunks_exact(current.width as usize * 4))
        .enumerate()
    {
        assert_eq!(&before[..24 * 4], &after[..24 * 4], "old view at row {y}");
    }
}

#[test]
fn six_page_samples_register_before_sticky_detection_and_keep_only_the_ends() {
    use crate::long_capture::{OutputTarget, PanoramicSession, SpatialAppend};
    let cancel = AtomicBool::new(false);
    let mut session = PanoramicSession::new(
        synth_webpage(0, true),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for i in 1..6 {
        let off = i * 41;
        assert_eq!(
            session
                .append(synth_webpage(off, i % 2 == 0), &cancel)
                .unwrap(),
            SpatialAppend::Added {
                x: 0,
                y: i64::from(off)
            }
        );
    }
    let map = session.preview_minimap(&cancel).unwrap();
    assert_eq!(map.active_viewport, (0, 205, 160, 240));
    assert!(map.sticky_detected);
    let result = session.compose(&cancel).unwrap();
    assert_eq!((result.width, result.height), (160, 445));
    let row = 160 * 4;
    assert_eq!(
        &result.pixels[..24 * row],
        &synth_webpage(0, true).bytes()[..24 * row]
    );
    assert_eq!(
        &result.pixels[421 * row..],
        &synth_webpage(205, false).bytes()[216 * row..]
    );
    for (y, line) in result
        .pixels
        .chunks_exact(row)
        .enumerate()
        .take(421)
        .skip(24)
    {
        for (x, p) in line.chunks_exact(4).enumerate() {
            assert!(
                p[3] == 255 && p != [28, 30, 36, 255],
                "unfilled or repeated footer at {x},{y}"
            );
            // No frame covers the body behind the very last button: the
            // penultimate frame already shows its footer from row 380 on.
            if p == [56, 255, 217, 255] {
                assert!(
                    (x as i32 - 138).pow(2) + (y as i32 - 393).pow(2) <= 100,
                    "repeated FAB at {x},{y}"
                );
            }
        }
    }
}

#[test]
fn detects_translucent_top_bar_blinking_footer_and_floating_fab() {
    let f0 = synth_webpage(0, true);
    let f1 = synth_webpage(40, false);
    let f2 = synth_webpage(80, true);
    let f3 = synth_webpage(120, false);
    let frames = [&f0, &f1, &f2, &f3];
    let motions = [(0i64, 40i64), (0, 40), (0, 40)];
    let cancel = AtomicBool::new(false);
    let mask =
        analyze_temporal_stability(&frames, &motions, StickyConfig::default(), &cancel).unwrap();

    assert!(
        mask.bands.top >= 24,
        "top band too small: {}",
        mask.bands.top
    );
    assert!(
        mask.bands.bottom >= 24,
        "bottom band too small: {}",
        mask.bands.bottom
    );
    assert!(
        mask.is_fab_pixel(138, 188),
        "floating FAB center must be masked"
    );
    assert!(
        !mask.is_fab_pixel(40, 100),
        "scrolled body content must NOT be masked as FAB"
    );
}
