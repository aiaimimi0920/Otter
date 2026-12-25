//! Browser edge controls, a repaint during docking, and smooth wheel capture.
use super::*;

#[test]
fn exact_scroll_retains_coverage_not_every_third_viewport_step() {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        crop_world(0, 0, 320, 210),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for i in 1..63 {
        let y = i * 63;
        assert_eq!(
            s.append(crop_world(0, y, 320, 210), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    let expected = crop_world(0, 0, 320, 4116);
    let out = s.compose(&cancel).unwrap();
    assert_eq!((out.width, out.height), expected.dimensions());
    assert!(&*out.pixels == expected.bytes());
    assert_eq!(s.preview_minimap(&cancel).unwrap().frame_count, 63);
    eprintln!(
        "exact-scroll retained={} raw_bytes={}",
        s.frames.len(),
        s.input_total * 4
    );
    assert!(s.frames.len() <= 34);
}

#[test]
fn minimap_snake_preserves_every_sample_across_retrace_and_holes() {
    let cancel = AtomicBool::new(false);
    let mut frames = Vec::new();
    for j in 0..7 {
        for i in 0..9 {
            let x = (if j % 2 == 0 { i } else { 8 - i }) * 96 - 384;
            let y = j * 122 - 366;
            let x = if j == 3 && i == 4 { x - 96 } else { x };
            frames.push(SpatialFrame {
                frame: crop_world(x + 512, y + 512, 160, 172),
                x: x.into(),
                y: y.into(),
            });
        }
    }
    let render = || render_minimap(&frames, &EMPTY_MASK, (0, 0, 160, 172), false, &cancel).unwrap();
    let map = render();
    assert!(map.has_holes);
    let mut covered = 0;
    for (i, p) in map.image.pixels.chunks_exact(4).enumerate() {
        let (w, h) = (map.image.width, map.image.height);
        let x = ((i as u32 % w * 2 + 1) * map.envelope_size.0 / (2 * w)) as i32 - 384;
        let y = ((i as u32 / w * 2 + 1) * map.envelope_size.1 / (2 * h)) as i32 - 366;
        if (64..96).contains(&x) && (50..122).contains(&y) {
            assert_eq!(p, [0; 4]);
        } else {
            let [b, g, r] = board_pixel(x + 512, y + 512);
            assert_eq!(p, [b, g, r, 255], "{x},{y}");
            covered += 1u64;
        }
    }
    assert_eq!(
        u64::from(map.coverage_pct),
        covered * 400 / map.image.pixels.len() as u64
    );
    if !cfg!(debug_assertions) {
        let mut timings = [0; 9];
        for t in &mut timings {
            let start = std::time::Instant::now();
            for _ in 0..20 {
                std::hint::black_box(render());
            }
            *t = start.elapsed().as_micros() / 20;
        }
        timings.sort_unstable();
        eprintln!("snake minimap us: {timings:?}");
    }
}

#[test]
fn a_frame_that_would_consume_finish_space_is_rejected_before_commit() {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        page(0, H, true, true),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    s.append(page(65, H, true, true), &cancel).unwrap();
    let old = (
        s.status(),
        s.position(),
        s.frame_count(),
        s.input_total,
        s.sticky_mask.clone(),
    );
    let before = s.compose(&cancel).unwrap();
    assert_eq!(
        s.append_with_headroom(
            page(125, H, true, true),
            (0, 0),
            Some(Axis::Vertical),
            &cancel,
            || (W * (H + 125) * 4 - 1) as usize
        ),
        Err(Error::InputLimit)
    );
    assert_eq!(
        (
            s.status(),
            s.position(),
            s.frame_count(),
            s.input_total,
            s.sticky_mask.clone()
        ),
        old
    );
    assert_eq!(s.frames.len(), s.motions.len() + 1);
    assert_eq!(&*s.compose(&cancel).unwrap().pixels, &*before.pixels);
    assert_eq!(
        s.append(page(125, H, true, true), &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 125 }
    );
}

#[test]
fn an_outer_blank_margin_wider_than_the_article_gap_does_not_hide_the_dock() {
    let cancel = AtomicBool::new(false);
    let wide = |offset, height, capture| {
        let f = page(offset, height, capture, true);
        let width = 650;
        let mut bytes = vec![255; (width * height * 4) as usize];
        for (dst, src) in bytes
            .chunks_exact_mut(width as usize * 4)
            .zip(f.bytes().chunks_exact(W as usize * 4))
        {
            dst[..src.len()].copy_from_slice(src);
        }
        Frame::new(width, height, bytes.into()).unwrap()
    };
    let order = [0, 61, 117, 203, 289, 375, 461, 547, 633];
    let mut s = PanoramicSession::new(wide(0, H, true), Default::default(), OutputTarget::Document)
        .unwrap();
    for &y in &order[1..] {
        assert_eq!(
            s.append(wide(y, H, true), &cancel).unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
    }
    verify_render(&mut s, &wide(0, H + 633, false), &order);
}

#[test]
fn smooth_scroll_keeps_the_dock_and_releases_redundant_samples() {
    let cancel = AtomicBool::new(false);
    let order: Vec<_> = (0..=720).step_by(12).collect();
    for mode in [LongCaptureMode::Auto1D, LongCaptureMode::Panoramic2D] {
        let mut s = PanoramicSession::new(
            page(0, H, true, true),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        s.set_mode(mode);
        for &y in &order[1..] {
            assert_eq!(
                s.append_on_axis(
                    page(y, H, true, true),
                    (0, 0),
                    Some(Axis::Vertical),
                    &cancel
                )
                .unwrap(),
                SpatialAppend::Added { x: 0, y: y.into() }
            );
        }
        assert_eq!(s.frame_count(), order.len());
        assert!(
            s.frames.len() <= 20,
            "{mode:?}: retained {} frames",
            s.frames.len()
        );
        assert_eq!(s.input_total, (s.frames.len() as u64) * u64::from(W * H));
        assert_eq!(s.preview_minimap(&cancel).unwrap().frame_count, order.len());
        verify_render(&mut s, &page(0, H + 720, false, true), &order);
    }
}

fn browser_frame(y0: u32, track: bool, capture: bool) -> Frame {
    let height = if capture { H } else { H + 720 };
    let mut bytes = page(y0, height, capture, false).bytes().to_vec();
    for y in 0..height {
        for x in 0..W {
            let color = if !capture && x >= W - 40 && y >= BAR {
                255
            } else if !capture {
                continue;
            } else if track && x >= W - 7 {
                if x > W - 7 && x < W - 1 && (8 + y0 / 4..70 + y0 / 4).contains(&y) {
                    155
                } else {
                    44
                }
            } else if (W - 34..W - 15).contains(&x) && (267..338).contains(&y) {
                if x == W - 34 || x == W - 16 || y == 267 || y == 337 {
                    233
                } else if (x % 6 < 3) && (y % 32 < 12) {
                    61
                } else {
                    255
                }
            } else if y0 > 0 && (9..15).contains(&y) && (41..191).contains(&x) {
                80
            } else if x >= W - 40 && y >= BAR {
                255
            } else {
                continue;
            };
            let i = ((y * W + x) * 4) as usize;
            bytes[i..i + 3].fill(color);
        }
    }
    Frame::new(W, height, bytes.into()).unwrap()
}

#[test]
fn moving_scroll_thumb_and_stacked_help_buttons_do_not_repeat_or_cut_the_header() {
    let cancel = AtomicBool::new(false);
    for track in [true, false] {
        let mut s = PanoramicSession::new(
            browser_frame(0, track, true),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        for y in (72..=648).step_by(72).chain([718, 720]) {
            assert_eq!(
                s.append(browser_frame(y, track, true), &cancel).unwrap(),
                SpatialAppend::Added { x: 0, y: y.into() }
            );
        }
        verify_render(&mut s, &browser_frame(0, track, false), &[u32::from(track)]);
    }
}
