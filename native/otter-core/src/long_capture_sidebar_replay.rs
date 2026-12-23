//! Replays of crossing the dock on the final step and repainting after it.
use super::*;

#[test]
fn the_gap_between_link_baselines_is_not_a_column_separator() {
    // At this scale a 48-row sampling grid sees only the leading icons.
    let height = 1152;
    let mut bytes = vec![255; (W * height * 4) as usize];
    for y in 0..height {
        for x in 0..W {
            if x < 301 || (353..385).contains(&x) || (x >= 385 && y % 24 < 9) {
                let i = ((y * W + x) * 4) as usize;
                bytes[i..i + 3].fill(if y % 2 == 0 { 32 } else { 72 });
            }
        }
    }
    for header in [0, height / 4] {
        // A fixed toolbar can cover the gap for more than 1/8 of a short crop.
        bytes[..(header * W * 4) as usize].fill(75);
        let frame = Frame::new(W, height, bytes.clone().into()).unwrap();
        let column =
            crate::long_capture::sticky::sidebar::gutters(&frame, &frame, header)[0].unwrap();
        assert!((301..353).contains(&column.lo), "{header}: {column:?}");
    }
}

#[test]
fn repeated_physical_pans_past_the_dock_keep_one_list_and_new_footer() {
    let cancel = AtomicBool::new(false);
    let bottom = 806;
    let order = [
        0, 61, 165, 231, 307, 394, 486, 541, 621, 706, bottom, 820, 870, 934, 998, 1062,
    ];
    let page_at = |offset: u32, height, capture| {
        let base = page(offset.min(bottom), height, capture, true);
        let mut bytes = base.bytes().to_vec();
        if capture && offset > bottom {
            let pan = offset - bottom;
            let lower = page(bottom, H + pan, true, true);
            bytes.copy_from_slice(&lower.bytes()[(pan * W * 4) as usize..]);
        }
        // A single repaint in the overlap must not resurrect the entire list.
        if capture && offset == 998 {
            let i = ((121 * W + 402) * 4) as usize;
            bytes[i..i + 3].fill(252);
        }
        // A newly revealed, unrelated link in the same column must survive.
        if (offset..offset + height).contains(&1210) {
            let i = (((1210 - offset) * W + 371) * 4) as usize;
            for p in bytes[i..i + 380].chunks_exact_mut(4) {
                p[..3].fill(18);
            }
        }
        Frame::new(W, height, bytes.into()).unwrap()
    };
    let mut s = PanoramicSession::new(
        page_at(0, H, true),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for pair in order.windows(2) {
        let y = pair[1];
        let pan = if y > bottom {
            i64::from(y - pair[0])
        } else {
            0
        };
        assert_eq!(
            s.append_on_axis(page_at(y, H, true), (0, pan), Some(Axis::Vertical), &cancel)
                .unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
        if y >= bottom {
            verify_render(&mut s, &page_at(0, H + y, false), &order);
            s.set_sticky_enabled(true);
        }
    }
}

#[test]
fn finishing_on_the_crossing_keeps_the_tail_once_without_a_stationary_pair() {
    for order in [&[0, 168][..], &[0, 53, 193], &[168, 0], &[193, 53, 0]] {
        verify(order, true);
    }
}

// Crop through the text rather than at the outside of the sidebar. The
// compact toolbar that appears after scrolling crosses the column separator.
fn browser(width: u32, offset: u32, height: u32, capture: bool, jitter: bool) -> Frame {
    let base = page(offset, height, capture, true);
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let i = (y * W * 4) as usize;
        let start = bytes.len();
        bytes.extend_from_slice(&base.bytes()[i..i + (width * 4) as usize]);
        if y < BAR && offset > 0 && (7..24).contains(&y) {
            for px in bytes[start + 322 * 4..start + 359 * 4].chunks_exact_mut(4) {
                px[..3].copy_from_slice(&[30, 60, 202]);
            }
        }
        if jitter && y >= BAR && (y / 17) % 3 == 1 && y + 1 < height {
            let next = i + (W * 4) as usize;
            bytes[start + 353 * 4..]
                .copy_from_slice(&base.bytes()[next + 353 * 4..next + width as usize * 4]);
        }
        if y + 8 >= height {
            for px in bytes[start..].chunks_exact_mut(4) {
                px[..3].fill(128);
            }
        }
    }
    Frame::new(width, height, bytes.into()).unwrap()
}

#[test]
fn partial_sidebar_with_repainted_baselines_preserves_links_and_outer_bars() {
    let cancel = AtomicBool::new(false);
    for width in [392, W] {
        for order in [
            &[0, 165][..],
            &[0, 61, 165, 231, 307, 394, 486, 541, 621, 706],
            &[0, 61, 117, 192, 271, 383, 461, 552],
            &[552, 461, 383, 271, 192, 117, 61, 0],
            &[706, 621, 541, 486, 394, 307, 231, 165, 61, 0],
        ] {
            let mut s = PanoramicSession::new(
                browser(width, order[0], H, true, false),
                Default::default(),
                OutputTarget::Document,
            )
            .unwrap();
            for (i, &y) in order.iter().enumerate().skip(1) {
                let frame = browser(width, y, H, true, y > 180 && i % 2 == 1);
                assert_eq!(
                    s.append(frame, &cancel).unwrap(),
                    SpatialAppend::Added {
                        x: 0,
                        y: i64::from(y) - i64::from(order[0])
                    },
                    "width={width} order={order:?} at {y}"
                );
            }
            let expected = browser(width, 0, H + order.iter().max().unwrap(), false, false);
            verify_render(&mut s, &expected, order);
        }
    }
}

#[test]
fn a_small_moving_card_is_not_evidence_for_replacing_a_whole_column() {
    let cancel = AtomicBool::new(false);
    let card = |offset: u32| {
        let mut bytes = page(offset, H, true, false).bytes().to_vec();
        for y in BAR..H {
            let start = ((y * W + 353) * 4) as usize;
            let end = ((y + 1) * W * 4) as usize;
            bytes[start..end].fill(255);
            let v = y + offset / 2;
            if (138..190).contains(&v) {
                for (x, p) in bytes[start..end].chunks_exact_mut(4).enumerate() {
                    if (x as u32 * 9 + v * 13) % 37 < 11 {
                        p[..3].fill(74);
                    }
                }
            }
        }
        Frame::new(W, H, bytes.into()).unwrap()
    };
    let mut s = PanoramicSession::new(card(0), Default::default(), OutputTarget::Document).unwrap();
    assert_eq!(
        s.append(card(108), &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 108 }
    );
    assert!(s.sticky_mask.sidebars.is_empty());
    let out = s.compose(&cancel).unwrap();
    assert_eq!(&out.pixels[..card(0).bytes().len()], card(0).bytes());
}

// A compact list expands after docking. The first few baselines round in
// opposite directions; the last lines of the short version have extra spacing.
fn expanding(offset: u32, height: u32, expected: bool, unrelated: bool) -> Frame {
    let mut bytes = page(offset, height, !expected, false).bytes().to_vec();
    let short = !expected && offset == 0;
    for y in BAR..height {
        let start = ((y * W + 353) * 4) as usize;
        let end = ((y + 1) * W * 4) as usize;
        bytes[start..end].fill(255);
        let shift = if expected || short { 12 } else { 0 };
        let mut row = y - shift;
        if short && row >= 182 {
            row -= 4;
        }
        if short && (row / 16) % 2 == 0 && row < 178 {
            row += 1;
        }
        if !(48..if short { 224 } else { 304 }).contains(&row) || row % 16 >= 7 {
            continue;
        }
        for (x, p) in bytes[start..end].chunks_exact_mut(4).enumerate() {
            let seed = if short && unrelated { 117 } else { 0 };
            if x < 82 + row as usize / 16 * 23 % 45
                && board_pixel(x as i32 + seed, row as i32)[0] < 96
            {
                p[..3].fill(if short { 83 } else { 64 });
            }
        }
    }
    Frame::new(W, height, bytes.into()).unwrap()
}

#[test]
fn expanded_list_replaces_the_short_prefix_in_both_scroll_directions() {
    let cancel = AtomicBool::new(false);
    for order in [
        &[0, 102, 221, 354, 498, 610][..],
        &[610, 498, 354, 221, 102, 0],
        &[354, 221, 102, 0, 102, 221, 354, 498, 610],
    ] {
        let mut s = PanoramicSession::new(
            expanding(order[0], H, false, false),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        for &offset in &order[1..] {
            assert_eq!(
                s.append(expanding(offset, H, false, false), &cancel)
                    .unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: i64::from(offset) - i64::from(order[0])
                }
            );
        }
        verify_render(&mut s, &expanding(0, H + 610, true, false), order);
    }
}

#[test]
fn late_expansion_uses_the_last_moving_prefix_not_the_top_of_the_page() {
    let cancel = AtomicBool::new(false);
    let order = [0, 142, 244, 363, 496, 640, 752];
    let sample = |offset: u32, height: u32, expected: bool| {
        let mut bytes = page(offset, height, !expected, false).bytes().to_vec();
        let list = expanding(offset.saturating_sub(142), H, expected, false);
        for y in BAR..height {
            let start = ((y * W + 353) * 4) as usize;
            let end = ((y + 1) * W * 4) as usize;
            bytes[start..end].fill(255);
            let row = y.saturating_sub(142u32.saturating_sub(offset));
            if (BAR..H).contains(&row) {
                let from = ((row * W + 353) * 4) as usize;
                bytes[start..end].copy_from_slice(&list.bytes()[from..from + end - start]);
            }
        }
        Frame::new(W, height, bytes.into()).unwrap()
    };
    let mut s = PanoramicSession::new(
        sample(0, H, false),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for &y in &order[1..] {
        assert_eq!(
            s.append(sample(y, H, false), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    verify_render(&mut s, &sample(0, H + 752, true), &order);
}

#[test]
fn matching_line_spacing_without_matching_text_preserves_the_original_panel() {
    let cancel = AtomicBool::new(false);
    let first = expanding(0, H, false, true);
    let mut s =
        PanoramicSession::new(first.clone(), Default::default(), OutputTarget::Document).unwrap();
    for y in [102, 221, 354, 498] {
        assert!(matches!(
            s.append(expanding(y, H, false, false), &cancel).unwrap(),
            SpatialAppend::Added { .. }
        ));
    }
    let out = s.compose(&cancel).unwrap();
    for y in BAR..250 {
        let start = ((y * W + 353) * 4) as usize;
        let end = ((y + 1) * W * 4) as usize;
        assert_eq!(
            &out.pixels[start..end],
            &first.bytes()[start..end],
            "row {y}"
        );
    }
}

#[test]
fn clipped_repeat_after_docking_does_not_reappear_over_the_page_footer() {
    let cancel = AtomicBool::new(false);
    let sample = |offset: u32, height: u32, expected: bool| {
        let mut bytes = expanding(offset, height, expected, false).bytes().to_vec();
        if !expected && offset == 804 {
            // At the bottom the view begins partway through the first link.
            let document = expanding(0, H + offset, true, false);
            let i = (offset * W * 4) as usize;
            let n = (BAR * W * 4) as usize;
            bytes[..n].copy_from_slice(&document.bytes()[i..i + n]);
            for y in BAR - 19..H - 19 {
                let i = ((y * W + 353) * 4) as usize;
                let j = ((y + 1) * W * 4) as usize;
                bytes.copy_within(i + 19 * W as usize * 4..j + 19 * W as usize * 4, i);
            }
        }
        if expected || offset == 804 {
            let start = (((height - 13) * W + 365) * 4) as usize;
            for p in bytes[start..start + 80].chunks_exact_mut(4) {
                p[..3].fill(76);
            }
        }
        Frame::new(W, height, bytes.into()).unwrap()
    };
    for back in [false, true] {
        for pan in [true, false] {
            let mut order = vec![0, 102, 221, 354, 498, 610, 785, 804];
            if back {
                order.reverse();
            }
            let mut s = PanoramicSession::new(
                sample(order[0], H, false),
                Default::default(),
                OutputTarget::Document,
            )
            .unwrap();
            for pair in order.windows(2) {
                let y = pair[1];
                let dy = if pan && pair.contains(&804) {
                    i64::from(y) - i64::from(pair[0])
                } else {
                    0
                };
                assert_eq!(
                    s.append_at(sample(y, H, false), (0, dy), &cancel).unwrap(),
                    SpatialAppend::Added {
                        x: 0,
                        y: i64::from(y) - i64::from(order[0])
                    },
                    "{order:?} pan={pan} at {y}"
                );
            }
            verify_render(&mut s, &sample(0, H + 804, true), &order);
        }
    }
}
