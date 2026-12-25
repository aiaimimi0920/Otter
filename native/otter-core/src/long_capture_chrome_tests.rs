//! A sparse toolbar, a late-docking list and a scrolling article share one viewport.
use super::*;

#[path = "long_capture_browser_tests.rs"]
mod browser;
#[path = "long_capture_sidebar_lines_tests.rs"]
mod lines;
#[path = "long_capture_sidebar_replay.rs"]
mod replay;

const W: u32 = 480;
const H: u32 = 360;
const DOCK: u32 = 117;
const BAR: u32 = 32;

fn page(offset: u32, height: u32, capture: bool, list: bool) -> Frame {
    let mut pixels = vec![255; (W * height * 4) as usize];
    for y in 0..height {
        let row = offset + y;
        let side = if capture && list {
            offset.min(DOCK) + y
        } else {
            row
        };
        for x in 0..W {
            let color = if (capture && y < BAR) || row < BAR {
                if ((y == 6 || y == 25) && (8..355).contains(&x))
                    || ((x == 8 || x == 354) && (6..=25).contains(&y))
                    || ((12..21).contains(&y) && (284..316).contains(&x) && x % 7 < 3)
                    || ((10..19).contains(&y) && (420..461).contains(&x) && x % 9 < 5)
                {
                    [230, 111, 50]
                } else {
                    [255; 3]
                }
            } else if x < 301 && x > 10 && row % 39 < 19 && x < 178 + (row / 39 * 47) % 121 {
                board_pixel(x as i32, row as i32)
            } else if x >= 353 && side < DOCK + BAR && side % 20 < 9 && x % 8 < 4 {
                [137, 70, 80]
            } else if x >= 353
                && (DOCK + BAR..DOCK + 310).contains(&side)
                && (side - DOCK) % 17 < 8
                && (x * 17 + side * 23) % 29 < 12
            {
                [145, 84, 24]
            } else {
                continue;
            };
            let i = ((y * W + x) * 4) as usize;
            pixels[i..i + 3].copy_from_slice(&color);
        }
    }
    Frame::new(W, height, pixels.into()).unwrap()
}

fn verify(order: &[u32], list: bool) {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        page(order[0], H, true, list),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for &y in &order[1..] {
        assert_eq!(
            s.append(page(y, H, true, list), &cancel).unwrap(),
            SpatialAppend::Added {
                x: 0,
                y: i64::from(y) - i64::from(order[0])
            },
            "{order:?} at {y}"
        );
    }
    let expected = page(0, H + order.iter().max().unwrap(), false, list);
    verify_render(&mut s, &expected, order);
}

fn verify_render(s: &mut PanoramicSession, expected: &Frame, order: &[u32]) {
    let cancel = AtomicBool::new(false);
    let width = expected.width;
    let out = s.compose(&cancel).unwrap();
    assert_eq!((out.width, out.height), expected.dimensions());
    let mismatch = out
        .pixels
        .chunks_exact(4)
        .zip(expected.bytes().chunks_exact(4))
        .position(|(a, b)| a != b)
        .map(|i| (i % width as usize, i / width as usize));
    assert_eq!(
        mismatch, None,
        "{order:?}: repeated toolbar, missing text or split list"
    );
    let map = s.preview_minimap(&cancel).unwrap().image;
    for (i, p) in map.pixels.chunks_exact(4).enumerate() {
        let x = (2 * (i as u32 % map.width) + 1) * width / (2 * map.width);
        let y = (2 * (i as u32 / map.width) + 1) * out.height / (2 * map.height);
        let j = ((y * width + x) * 4) as usize;
        assert_eq!(p, &expected.bytes()[j..j + 4], "{order:?}: preview {x},{y}");
    }
    s.set_sticky_enabled(false);
    assert!(
        &*s.compose(&cancel).unwrap().pixels != expected.bytes(),
        "raw capture must remain available"
    );
}

#[test]
fn short_pan_at_scroll_end_does_not_backfill_a_partial_toolbar() {
    let cancel = AtomicBool::new(false);
    let bottom = 806;
    let screen = |y, height| {
        let mut data = page(y, height, true, false).bytes().to_vec();
        for row in BAR..height {
            for x in 0..W {
                let i = ((row * W + x) * 4) as usize;
                data[i..i + 3].copy_from_slice(&board_pixel(x as i32, (row + y) as i32));
            }
        }
        // A floating panel obscures earlier samples exactly where a short
        // pan would otherwise paste the bottom of the toolbar button.
        for row in 130..330 {
            let start = ((row * W + 153) * 4) as usize;
            for p in data[start..start + 39 * 4].chunks_exact_mut(4) {
                p[..3].fill(104 + (row % 47) as u8);
            }
        }
        for row in 7..25 {
            let start = ((row * W + 146) * 4) as usize;
            for p in data[start..start + 89 * 4].chunks_exact_mut(4) {
                p[..3].copy_from_slice(&[221, 108, 42]);
            }
        }
        Frame::new(W, height, data.into()).unwrap()
    };
    for step in [135, 145, 153] {
        let mut s = PanoramicSession::new(screen(0, H), Default::default(), OutputTarget::Document)
            .unwrap();
        for y in (0..=bottom / step).rev().map(|n| bottom - n * step) {
            assert_eq!(
                s.append(screen(y, H), &cancel).unwrap(),
                SpatialAppend::Added { x: 0, y: y.into() }
            );
        }
        let before = s.compose(&cancel).unwrap();
        let mut dy = 0;
        for pan in [8, 16, 64] {
            let lower = screen(bottom, H + pan);
            let bytes = lower.bytes()[(pan * W * 4) as usize..].to_vec();
            let frame = Frame::new(W, H, bytes.into()).unwrap();
            assert_eq!(
                s.append_at(frame, (0, i64::from(pan - dy)), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: (bottom + pan).into()
                }
            );
            dy = pan;
        }
        let out = s.compose(&cancel).unwrap();
        let start = (bottom * W * 4) as usize;
        let end = start + (BAR * W * 4) as usize;
        let changed = out.pixels[start..end]
            .chunks_exact(4)
            .zip(before.pixels[start..end].chunks_exact(4))
            .position(|(a, b)| a != b);
        assert_eq!(changed, None, "step {step}");
        let map = s.preview_minimap(&cancel).unwrap().image;
        for (i, p) in map.pixels.chunks_exact(4).enumerate() {
            let y = (2 * (i as u32 / map.width) + 1) * out.height / (2 * map.height);
            if (bottom..bottom + BAR).contains(&y) {
                assert_ne!(&p[..3], &[221, 108, 42], "toolbar in preview at {i}");
            }
        }
    }
}

#[test]
fn sparse_header_above_moving_columns_keeps_the_original_top_even_on_the_first_pair() {
    for order in [
        &[62, 0][..],
        &[281, 213, 126, 69, 0],
        &[134, 61, 0, 73, 174, 243],
    ] {
        verify(order, false);
    }
}

#[test]
fn fixed_search_bar_must_not_split_or_duplicate_a_late_docking_list() {
    for order in [
        &[0, 67, 149, 209, 278, 372, 481, 581][..],
        &[0, 165, 324, 502],
        &[543, 415, 324, 159, 65, 0],
        &[334, 230, 166, 68, 0, 133, 218, 345, 429],
    ] {
        verify(order, true);
    }
}

// Before docking, the browser rounds some text baselines to the next pixel
// and a floating help button crosses the last few rows of the list.
fn repainted(offset: u32) -> Frame {
    let base = page(offset, H, true, true);
    let mut bytes = base.bytes().to_vec();
    for y in BAR..H {
        let row = y + offset;
        if offset < DOCK && row >= DOCK + BAR {
            let shift = u32::from(((row - DOCK) / 17) % 3 == 1 && y + 1 < H);
            for x in 353..W {
                let i = ((y * W + x) * 4) as usize;
                let j = i + (shift * W * 4) as usize;
                for c in 0..3 {
                    bytes[i + c] = base.bytes()[j + c].saturating_add(3);
                }
            }
        }
        if (282..317).contains(&y) {
            for x in 458..W {
                let i = ((y * W + x) * 4) as usize;
                bytes[i..i + 3].fill(89);
            }
        }
    }
    Frame::new(W, H, bytes.into()).unwrap()
}

#[test]
fn a_redrawn_list_uses_one_intact_docked_sample_in_both_directions() {
    let cancel = AtomicBool::new(false);
    let docked = repainted(DOCK);
    for order in [[0, 67, 149, 209, 278, 372], [372, 278, 209, 149, 67, 0]] {
        let mut session = PanoramicSession::new(
            repainted(order[0]),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        for &offset in &order[1..] {
            assert_eq!(
                session.append(repainted(offset), &cancel).unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: i64::from(offset) - i64::from(order[0])
                }
            );
        }
        let image = session.compose(&cancel).unwrap();
        let check = |x: u32, y: u32, px: &[u8]| {
            if x < 353 || y < DOCK + BAR {
                return;
            }
            let i = (((y - DOCK) * W + x) * 4) as usize;
            assert_eq!(
                px,
                docked.bytes().get(i..i + 4).unwrap_or(&[255; 4]),
                "{order:?}: {x},{y}"
            );
        };
        for (i, p) in image.pixels.chunks_exact(4).enumerate() {
            check(i as u32 % W, i as u32 / W, p);
        }
        let map = session.preview_minimap(&cancel).unwrap().image;
        for (i, p) in map.pixels.chunks_exact(4).enumerate() {
            let x = (2 * (i as u32 % map.width) + 1) * W / (2 * map.width);
            let y = (2 * (i as u32 / map.width) + 1) * image.height / (2 * map.height);
            check(x, y, p);
        }
    }
}

#[test]
fn a_docked_list_must_not_cover_the_previous_link_with_a_toolbar_shadow() {
    let cancel = AtomicBool::new(false);
    let frame = |offset, bleed| {
        let mut bytes = page(offset, H, true, true).bytes().to_vec();
        for y in BAR..H {
            let row = y + offset.min(DOCK);
            if (DOCK + BAR..DOCK + BAR + 10).contains(&row) {
                let color = if offset >= DOCK { 241 } else { 43 };
                let i = ((y * W + 353) * 4) as usize;
                for p in bytes[i..((y + 1) * W * 4) as usize].chunks_exact_mut(4) {
                    p[..3].fill(color);
                }
                if bleed && offset >= DOCK && y == BAR + 1 {
                    // A small piece of moving content shows through the shadow.
                    let start = ((y * W + 360 + offset % 31) * 4) as usize;
                    for p in bytes[start..start + 40].chunks_exact_mut(4) {
                        p[..3].fill(32);
                    }
                }
            }
        }
        Frame::new(W, H, bytes.into()).unwrap()
    };
    for bleed in [false, true] {
        let mut s =
            PanoramicSession::new(frame(0, bleed), Default::default(), OutputTarget::Document)
                .unwrap();
        for offset in [67, 149, 209, 278] {
            assert!(matches!(
                s.append(frame(offset, bleed), &cancel).unwrap(),
                SpatialAppend::Added { .. }
            ));
        }
        let image = s.compose(&cancel).unwrap();
        let i = (((DOCK + BAR + 2) * W + 388) * 4) as usize;
        assert_eq!(&image.pixels[i..i + 3], &[43; 3], "bleed={bleed}");
    }
}

#[test]
fn a_repeating_column_cannot_supply_a_unique_partial_scroll() {
    let [a, b] = [0, 9].map(|dy| {
        let mut bytes = vec![255; (W * H * 4) as usize];
        for y in 0..H {
            for x in 350..W {
                if (y + dy) % 20 < 8 && x % 7 < 4 {
                    let i = ((y * W + x) * 4) as usize;
                    bytes[i..i + 3].fill(31);
                }
            }
        }
        Frame::new(W, H, bytes.into()).unwrap()
    });
    let column = crate::long_capture::sticky::sidebar::Column {
        lo: 330,
        hi: W,
        bg: [255; 3],
    };
    assert_eq!(
        column
            .partial_shift(&a, &b, 78, &AtomicBool::new(false))
            .unwrap(),
        None
    );
}
