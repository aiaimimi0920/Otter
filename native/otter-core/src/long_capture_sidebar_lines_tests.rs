//! Line-level regressions: a narrow marker and its label form one docked row.
use super::*;

#[path = "long_capture_sidebar_revisit_tests.rs"]
mod revisit;

const END: u32 = 804;

// The left-hand article scrolls. The right-hand list has a separate index,
// ragged labels and a final badge separated from the text by a small gap.
fn sample(offset: u32, height: u32, limit: u32, redraw: bool) -> Frame {
    let mut bytes = vec![255; (W * height * 4) as usize];
    for y in 0..height {
        let line = y + offset.saturating_sub(END);
        let row = y + offset;
        for x in 0..W {
            let color = if x < 292 {
                board_pixel(x as i32, row as i32)
            } else if x == 293 {
                // Tiny changing border: the article isn't byte-identical.
                [245 + (offset % 7) as u8; 3]
            } else if (END + H + 80..END + H + 89).contains(&row) && (352..458).contains(&x) {
                [70, 120, 95]
            } else if (20..limit).contains(&line) && line % 20 < 9 {
                if redraw && (line < 192 || x >= 370) {
                    continue;
                }
                if (340..350).contains(&x) && (x + line * 3) % 5 < 3 {
                    [if redraw { 151 } else { 144 }; 3]
                } else if (372..412 + line / 20 % 3 * 6).contains(&x)
                    && board_pixel(x as i32, line as i32)[0] < 111
                {
                    [40, 65, 201]
                } else if limit == 320 && (240..249).contains(&line) && (436..455).contains(&x) {
                    [240, 55, 60]
                } else {
                    continue;
                }
            } else {
                continue;
            };
            let i = ((y * W + x) * 4) as usize;
            bytes[i..i + 3].copy_from_slice(&color);
        }
    }
    Frame::new(W, height, bytes.into()).unwrap()
}

fn replay(height: u32, limit: u32, offsets: &[u32], repaint: bool) {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        sample(0, height, limit, false),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    let mut prev = 0;
    for &y in offsets {
        let redraw = repaint && (y == 472 || (y == END && height == H));
        let dy = y.saturating_sub(prev.max(END));
        assert_eq!(
            s.append_on_axis(
                sample(y, height, limit, redraw),
                (0, dy.into()),
                Some(Axis::Vertical),
                &cancel
            )
            .unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
        prev = y;
    }
    let expected = sample(0, height + prev, limit, false);
    verify_samples(s, expected, &cancel);
}

fn verify_samples(mut s: PanoramicSession, expected: Frame, cancel: &AtomicBool) {
    let out = s.compose(cancel).unwrap();
    assert_eq!((out.width, out.height), expected.dimensions());
    let map = s.preview_minimap(cancel).unwrap().image;
    for image in [&out, &map] {
        for (i, p) in image.pixels.chunks_exact(4).enumerate() {
            let x = (2 * (i as u32 % image.width) + 1) * W / (2 * image.width);
            let y = (2 * (i as u32 / image.width) + 1) * expected.height / (2 * image.height);
            if x != 293 {
                let j = ((y * W + x) * 4) as usize;
                assert_eq!(p, &expected.bytes()[j..j + 4], "{}px: {x},{y}", image.width);
            }
        }
    }
}

#[test]
fn separated_badge_is_not_a_corner_button() {
    replay(H, 320, &[96, 221, 343, 472, 573, 682, END], false);
}

#[test]
fn intermittent_partial_redraw_does_not_repeat_row_markers() {
    replay(H, 350, &[96, 221, 343, 472, 573, 682, END], true);
}

#[test]
fn a_later_exposure_replaces_masked_markers_with_real_document_ink() {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        sample(0, H, 320, false),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for offset in [96, 221, 343, 472] {
        let mut bytes = sample(offset, H, 320, false).bytes().to_vec();
        if offset >= 343 {
            for y in 0..H {
                let i = ((y * W + 300) * 4) as usize;
                let end = ((y + 1) * W * 4) as usize;
                if offset == 343 && y >= 244 && y + 13 < H {
                    let src = i + (13 * W * 4) as usize;
                    bytes.copy_within(src..src + 60 * 4, i);
                    bytes[i + 60 * 4..end].fill(255);
                } else {
                    bytes[i..end].fill(255);
                }
                if offset == 472 && (610..619).contains(&(offset + y)) {
                    for p in bytes[i + 40 * 4..i + 50 * 4].chunks_exact_mut(4) {
                        p[..3].fill(50);
                    }
                }
            }
        }
        let f = Frame::new(W, H, bytes.into()).unwrap();
        assert_eq!(
            s.append(f, &cancel).unwrap(),
            SpatialAppend::Added {
                x: 0,
                y: offset.into()
            }
        );
    }
    // Isolate the clean scanline path: no other floating mask should force
    // this repeated index through the general per-pixel compositor.
    let mut mask = StickyMask::empty();
    mask.sidebars = s.sticky_mask.sidebars.clone();
    s.sticky_mask = mask;
    let layout =
        crate::long_capture::sticky::sidebar::Layout::new(&s.frames, &s.sticky_mask, &cancel)
            .unwrap();
    assert!(
        matches!(layout.row(3,610), Some((col,None)) if col.contains(342)),
        "{:?}",
        s.sticky_mask.sidebars
    );
    assert!(layout.row(4, 610).is_none());
    let out = s.compose(&cancel).unwrap();
    for y in 590..640 {
        for x in 330..390 {
            let i = ((y * W + x) * 4) as usize;
            let expected = if (610..619).contains(&y) && (340..350).contains(&x) {
                50
            } else {
                255
            };
            assert_eq!(out.pixels[i], expected, "document pixel {x},{y}");
        }
    }
}

#[test]
fn shifted_marker_only_repaints_keep_the_list_and_unrelated_ink() {
    let cancel = AtomicBool::new(false);
    let render = |offset: u32, height: u32| {
        let mut bytes = sample(offset, height, 320, false).bytes().to_vec();
        // Give the otherwise periodic markers distinct strokes, like a
        // sequence of different indices rather than identical bullets.
        for y in 20..320 {
            if y % 20 < 9 {
                let x = 340 + (y / 20 * 7 + y % 20 * 3) % 10;
                let i = ((y * W + x) * 4) as usize;
                bytes[i..i + 3].fill(80 + (y / 20) as u8);
            }
        }
        let isolated: Vec<_> = (240..249)
            .map(|row| {
                let i = ((row * W + 340) * 4) as usize;
                bytes[i..i + 40].to_vec()
            })
            .collect();
        let shift = match offset {
            343 => 37,
            682 => 94,
            _ => 0,
        };
        for y in 0..height {
            let start = ((y * W + 300) * 4) as usize;
            let end = ((y + 1) * W * 4) as usize;
            if shift != 0 {
                // Only the last few indices remain, without their labels. One
                // stroke is cut in two, and an unrelated line sits below them.
                let row = y + shift;
                let skip = row < 220 || (264..267).contains(&row);
                if !skip && row < height {
                    let src = start + (shift * W * 4) as usize;
                    bytes.copy_within(src..src + 60 * 4, start);
                } else {
                    bytes[start..start + 60 * 4].fill(255);
                }
                bytes[start + 60 * 4..end].fill(255);
            }
            // One exact glyph at a different offset is not enough evidence.
            if (1002..1011).contains(&(y + offset)) {
                bytes[start + 40 * 4..start + 50 * 4]
                    .copy_from_slice(&isolated[(y + offset - 1002) as usize]);
            }
        }
        Frame::new(W, height, bytes.into()).unwrap()
    };
    let mut s =
        PanoramicSession::new(render(0, H), Default::default(), OutputTarget::Document).unwrap();
    for y in [96, 221, 343, 472, 573, 682, END] {
        assert_eq!(
            s.append(render(y, H), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    verify_samples(s, render(0, H + END), &cancel);
}

#[test]
fn horizontal_turn_does_not_reintroduce_the_rejoined_tail() {
    let cancel = AtomicBool::new(false);
    let height = 285;
    for (dx, repaint) in [(32i64, false), (-96, false), (32, true)] {
        let mut s = PanoramicSession::new(
            sample(0, height, 340, false),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        let mut prev = 0;
        for y in [96, 221, 343, 472, 573, 682, END, 827, 862, 930, 990] {
            let dy = y.saturating_sub(prev.max(END));
            assert_eq!(
                s.append_at(sample(y, height, 340, false), (0, dy.into()), &cancel)
                    .unwrap(),
                SpatialAppend::Added { x: 0, y: y.into() }
            );
            prev = y;
        }
        let mut expected = sample(0, height + prev, 340, false).bytes().to_vec();
        let last = sample(prev, height, 340, false);
        let mut data = vec![255; last.bytes().len()];
        for (dst, src) in data
            .chunks_exact_mut(W as usize * 4)
            .zip(last.bytes().chunks_exact(W as usize * 4))
        {
            let n = (W as usize - dx.unsigned_abs() as usize) * 4;
            let from = dx.max(0) as usize * 4;
            let to = (-dx).max(0) as usize * 4;
            dst[to..to + n].copy_from_slice(&src[from..from + n]);
        }
        if repaint {
            // A changed label must keep its unchanged index, but its intact
            // neighbouring lines are still duplicates of the retained list.
            for y in END + 300..END + 309 {
                let start = (((y - prev) * W + 320 - dx as u32) * 4) as usize;
                data[start + 220..start + 280].fill(55);
                let dest = ((y * W + 320) * 4) as usize;
                for (a, b) in expected[dest..dest + 480]
                    .chunks_exact_mut(4)
                    .zip(data[start..start + 480].chunks_exact(4))
                {
                    a[..3].copy_from_slice(&b[..3]);
                }
            }
        }
        let turned = Frame::new(W, height, data.into()).unwrap();
        assert_eq!(
            s.append_on_axis(turned, (dx, 0), Some(Axis::Horizontal), &cancel)
                .unwrap(),
            SpatialAppend::Added {
                x: dx,
                y: prev.into()
            }
        );
        let map = s.preview_minimap(&cancel).unwrap().image;
        let out = s.compose(&cancel).unwrap();
        assert_eq!((out.width, out.height), (W, height + prev));
        for (image, width, left) in [
            (&out, W, 0),
            (&map, W + dx.unsigned_abs() as u32, dx.min(0)),
        ] {
            for (i, p) in image.pixels.chunks_exact(4).enumerate() {
                let x = i64::from((2 * (i as u32 % image.width) + 1) * width / (2 * image.width))
                    + left;
                let y = (2 * (i as u32 / image.width) + 1) * out.height / (2 * image.height);
                if (320..i64::from(W)).contains(&x) {
                    let j = ((y * W + x as u32) * 4) as usize;
                    assert_eq!(p, &expected[j..j + 4], "dx={dx} repaint={repaint} {x},{y}");
                }
            }
        }
    }
}

#[test]
fn pan_rejoins_the_clipped_line_and_following_rows_but_not_the_footer() {
    for (height, repaint) in [(285, false), (285, true), (275, true)] {
        replay(
            height,
            340,
            &[96, 221, 343, 472, 573, 682, END, 827, 862, 930, 990],
            repaint,
        );
    }
}

#[test]
fn clipped_rank_and_tall_badges_rejoin_across_multiple_screen_heights() {
    let cancel = AtomicBool::new(false);
    for height in [245, 165, 133] {
        let render = |offset: u32, h: u32| {
            let mut data = sample(offset, h, 400, false).bytes().to_vec();
            for y in 0..h {
                let row = y + offset.saturating_sub(END);
                // A bright badge extends above/below an otherwise gray-numbered
                // link. It must not supply the color of the leading marker.
                if [100, 180, 220, 280, 360]
                    .iter()
                    .any(|&r| (r - 1..r + 10).contains(&row))
                {
                    let i = ((y * W + 425) * 4) as usize;
                    for p in data[i..i + 40].chunks_exact_mut(4) {
                        p[..3].copy_from_slice(&[255, 61, 12]);
                    }
                }
            }
            Frame::new(W, h, data.into()).unwrap()
        };
        let mut s = PanoramicSession::new(
            render(0, height),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        let mut prev = 0;
        let last = END + 480 - height;
        for y in (51..END)
            .step_by(51)
            .chain([END])
            .chain((END + 32..last).step_by(32))
            .chain([last])
        {
            let pan = y.saturating_sub(prev.max(END));
            assert_eq!(
                s.append_on_axis(
                    render(y, height),
                    (0, pan.into()),
                    Some(Axis::Vertical),
                    &cancel
                )
                .unwrap(),
                SpatialAppend::Added { x: 0, y: y.into() },
                "{height} at {y}"
            );
            prev = y;
        }
        let expected = render(0, last + height);
        verify_samples(s, expected, &cancel);
    }
}

#[test]
fn crop_pan_can_match_the_other_confirmed_raster_phase() {
    let cancel = AtomicBool::new(false);
    let first = sample(0, H, 300, false);
    let mut session =
        PanoramicSession::new(first, Default::default(), OutputTarget::Document).unwrap();
    for y in [96, 221, 343, 472, 573, 682, END, END + 37] {
        let mut f = sample(y, H, 300, false);
        if y == END {
            // One horizontal raster boundary crosses the middle of a glyph.
            let mut bytes = f.bytes().to_vec();
            for line in 244..260 {
                let i = ((line * W + 322) * 4) as usize;
                let j = ((line + 1) * W * 4) as usize;
                bytes.copy_within(i + W as usize * 4..j + W as usize * 4, i);
            }
            f = Frame::new(W, H, bytes.into()).unwrap();
        }
        assert_eq!(
            session
                .append_at(f, (0, i64::from(y.saturating_sub(END))), &cancel)
                .unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    let out = session.compose(&cancel).unwrap();
    for y in H..out.height {
        let i = ((y * W + 322) * 4) as usize;
        let j = ((y + 1) * W * 4) as usize;
        assert!(
            out.pixels[i..j].iter().all(|&b| b == 255),
            "repeated row {y}"
        );
    }
}

#[test]
fn alternating_fractional_dock_does_not_drift_with_the_page() {
    let cancel = AtomicBool::new(false);
    let frame = |offset, odd| {
        let mut data = sample(offset, H + 1, 300, false).bytes().to_vec();
        if odd {
            for y in 0..H {
                let i = ((y * W + 322) * 4) as usize;
                let j = ((y + 1) * W * 4) as usize;
                data.copy_within(i + W as usize * 4..j + W as usize * 4, i);
            }
        }
        data.truncate((W * H * 4) as usize);
        Frame::new(W, H, data.into()).unwrap()
    };
    let first = frame(0, false);
    let mut session =
        PanoramicSession::new(first.clone(), Default::default(), OutputTarget::Document).unwrap();
    for (i, y) in [106, 213, 324, 438, 561, 681, END].into_iter().enumerate() {
        assert_eq!(
            session.append(frame(y, i % 2 == 0), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    let output = session.compose(&cancel).unwrap();
    for y in 0..output.height {
        let i = ((y * W + 322) * 4) as usize;
        let j = ((y + 1) * W * 4) as usize;
        if y < H {
            assert!(
                &output.pixels[i..j] == &first.bytes()[i..j],
                "first list row {y}"
            );
        } else {
            assert!(
                output.pixels[i..j].iter().all(|&b| b == 255),
                "repeated row {y}"
            );
        }
    }
}
