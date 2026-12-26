use super::*;
use crate::translation_block_layout::{self as layout, Alignment, Metrics};

const SIZE: (u32, u32) = (200, 60);
const BLOCK: PixelRect = PixelRect {
    x: 64,
    y: 20,
    width: 72,
    height: 22,
};

fn fixture(mut rgb: impl FnMut(usize, usize) -> Rgb, alpha: u8) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..SIZE.1 as usize {
        for x in 0..SIZE.0 as usize {
            let [r, g, b] = rgb(x, y).map(|v| ((v as u16 * alpha as u16 + 127) / 255) as u8);
            pixels.extend([b, g, r, alpha]);
        }
    }
    pixels
}

fn stroke(pixels: &mut [u8], ink: Rgb) -> Vec<(usize, usize)> {
    let mut points = Vec::new();
    for (dx, dy) in [(0, 0), (22, 2), (41, 0)] {
        for y in (23 + dy)..(36 + dy) {
            for x in (72 + dx)..(81 + dx) {
                if x == 72 + dx || x == 80 + dx || y == 29 + dy {
                    let i = (y * SIZE.0 as usize + x) * 4;
                    let alpha = pixels[i + 3] as u16;
                    for (channel, v) in pixels[i..i + 3].iter_mut().zip(ink.into_iter().rev()) {
                        *channel = ((v as u16 * alpha + 127) / 255) as u8;
                    }
                    points.push((x, y));
                }
            }
        }
    }
    points
}

fn channel_error(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

#[test]
fn flat_paper_keeps_exact_feather_steps_and_ink() {
    let measure = std::env::var_os("OTTER_STRIP_BENCH").is_some();
    let size = (if measure { 1536 } else { 120 }, 56);
    let block = PixelRect {
        x: 8,
        y: 8,
        width: size.0 as usize - 16,
        height: 32,
    };
    let paper = [236, 241, 252];
    let ink = [14, 22, 33];
    let faint = [230, 235, 246];
    for fringe in [false, true] {
        let mut bytes = [252, 241, 236, 255u8].repeat(size.0 as usize * size.1 as usize);
        let mut expected = Vec::new();
        let rect = block.padded(PADDING, (size.0 as usize, size.1 as usize));
        for y in rect.y..rect.bottom() {
            for x in rect.x..rect.right() {
                let d = (x % 16).abs_diff(8).max(y.abs_diff(24).saturating_sub(9));
                let rgb = if d == 0 {
                    ink
                } else if fringe && d <= 5 {
                    faint
                } else {
                    paper
                };
                let i = (y * size.0 as usize + x) * 4;
                bytes[i..i + 3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
                let [r, g, b] = match d {
                    0..=2 => paper,
                    3 => color::mix(rgb, paper, 171),
                    4 => color::mix(rgb, paper, 85),
                    _ => rgb,
                };
                expected.extend([b, g, r, 255]);
            }
        }
        let source = Pixels::from(bytes);
        let n = if measure { 100 } else { 1 };
        let start = std::time::Instant::now();
        for _ in 0..n {
            let patch = inpaint_block(&source, size, block, false).unwrap();
            assert_eq!((patch.background, patch.ink), (paper, ink));
            assert!(patch.pixels[..] == expected, "fringe={fringe}");
        }
        if measure {
            eprintln!("flat fringe={fringe} {:?}", start.elapsed() / n);
        }
    }
}

#[test]
fn translation_inpaint_preserves_linear_and_bilinear_fields() {
    for (name, gradient, alpha, ink) in [
        ("horizontal", (1, 0, 0), 255, [255; 3]),
        ("diagonal", (1, 3, 0), 255, [255; 3]),
        ("bilinear", (1, 2, 1), 255, [255; 3]),
        ("light card", (0, 0, 0), 251, [15, 23, 42]),
    ] {
        let baseline = fixture(
            |x, y| {
                if name == "light card" {
                    return [226, 232, 240];
                }
                let d = (gradient.0 * x + gradient.1 * y) / 9 + gradient.2 * x * y / 1700;
                [25 + d as u8, 35 + d as u8, 96 + d as u8]
            },
            alpha,
        );
        let mut drawn = baseline.clone();
        let points = stroke(&mut drawn, ink);
        let source = Pixels::from(drawn);
        let patch = inpaint_block(&source, SIZE, BLOCK, false).unwrap();
        assert_eq!(patch.kind, BackdropKind::Inpaint, "{name}");
        assert!(
            channel_error(&patch.ink, &ink) <= 2,
            "{name}: {:?}",
            patch.ink
        );
        assert!(
            color::contrast(patch.ink, patch.background) >= 4.5,
            "{name}"
        );
        let mut max_error = 0;
        for y in patch.rect.y..patch.rect.bottom() {
            for x in patch.rect.x..patch.rect.right() {
                let src = (y * SIZE.0 as usize + x) * 4;
                let dst = ((y - patch.rect.y) * patch.rect.width + x - patch.rect.x) * 4;
                let p = &patch.pixels[dst..dst + 4];
                max_error = max_error.max(channel_error(p, &baseline[src..src + 4]));
                assert_eq!(p[3], alpha);
                assert!(p[..3].iter().all(|&c| c <= alpha));
            }
        }
        assert!(max_error <= 3, "{name}: channel error {max_error}");
        let (x, y) = points[0];
        let native = (y * SIZE.0 as usize + x) * 4;
        assert_ne!(&source[native..native + 4], &baseline[native..native + 4]);
    }
}

#[test]
fn translation_inpaint_removes_ink_but_keeps_inline_faces_and_their_edges() {
    let block = PixelRect {
        height: 12,
        ..BLOCK
    };
    for (name, paper, face, ink) in [
        ("light", [255; 3], [227; 3], [61; 3]),
        ("dark", [30, 34, 40], [50, 56, 68], [248; 3]),
    ] {
        let baseline = fixture(
            |x, y| {
                if !(19..34).contains(&y) {
                    return paper;
                }
                for (left, right) in [(70, 92), (99, 127)] {
                    if (left..right).contains(&x) {
                        let dx = (x - left).min(right - 1 - x);
                        let dy = (y - 19).min(33 - y);
                        return match (dx, dy) {
                            (0, 0) => paper,
                            (0, _) | (_, 0) => color::mix(face, paper, 72),
                            _ => face,
                        };
                    }
                }
                paper
            },
            255,
        );
        let mut drawn = baseline.clone();
        let weak = (24 * SIZE.0 as usize + 125) * 4;
        drawn[weak..weak + 3].iter_mut().for_each(|c| *c ^= 3);
        for x in [65, 74, 79, 87, 104, 111, 119, 131] {
            for y in 22..32 {
                let i = (y * SIZE.0 as usize + x) * 4;
                drawn[i..i + 3].copy_from_slice(&[ink[2], ink[1], ink[0]]);
                // A weak fringe on the face must not be copied as part of the contour.
                drawn[i + 4..i + 7].iter_mut().for_each(|c| *c ^= 3);
            }
        }
        let patch = inpaint_block(&Pixels::from(drawn), SIZE, block, false).unwrap();
        assert_eq!(patch.kind, BackdropKind::Inpaint, "{name}");
        assert_eq!(patch.ink, ink, "{name}");
        assert_eq!(patch.background, face, "{name}");
        for (row, bytes) in patch.pixels.chunks_exact(patch.rect.width * 4).enumerate() {
            let i = ((patch.rect.y + row) * SIZE.0 as usize + patch.rect.x) * 4;
            assert_eq!(bytes, &baseline[i..i + bytes.len()], "{name}, row {row}");
        }
    }
}

#[test]
fn translation_inpaint_ignores_neighbor_ink_beyond_a_clean_side_gutter() {
    for side in [BLOCK.x - PADDING - 2, BLOCK.right() + PADDING + 1] {
        let mut drawn = fixture(
            |x, y| {
                if x == side && (23..34).contains(&y) && y % 4 != 0 {
                    [48; 3]
                } else {
                    [255; 3]
                }
            },
            255,
        );
        stroke(&mut drawn, [40; 3]);
        let p = inpaint_block(&Pixels::from(drawn), SIZE, BLOCK, false).unwrap();
        assert_eq!(p.background, [255; 3]);
        assert!(p.pixels.iter().all(|&v| v == 255), "side {side}");
    }
}

#[test]
fn translation_inpaint_rejects_weak_rules_and_unfilled_text_outlines() {
    for (name, filled, sides, alpha) in [
        ("parallel rules", false, false, 255),
        ("outlined glyph", false, true, 255),
        ("translucent", true, true, 185),
    ] {
        let drawn = fixture(
            |x, y| {
                if (78..122).contains(&x) && (21..41).contains(&y) {
                    if (26..37).contains(&y) && x % 6 == 0 {
                        return [32; 3];
                    }
                    if filled || y == 21 || y == 40 || (sides && (x == 78 || x == 121)) {
                        return [225; 3];
                    }
                }
                [255; 3]
            },
            alpha,
        );
        let p = inpaint_block(&Pixels::from(drawn), SIZE, BLOCK, false).unwrap();
        assert!(p.pixels.chunks_exact(4).all(|v| v == [alpha; 4]), "{name}");
    }
}

#[test]
fn translation_inpaint_photo_does_not_retain_old_glyphs_or_modify_padding() {
    let baseline = fixture(
        |x, y| {
            if (x + y) % 2 == 0 {
                [20, 24, 35]
            } else {
                [240, 230, 220]
            }
        },
        255,
    );
    let mut drawn = baseline.clone();
    let points = stroke(&mut drawn, [255, 0, 63]);
    let p = inpaint_block(&Pixels::from(drawn), SIZE, BLOCK, false).unwrap();
    assert_eq!(p.kind, BackdropKind::Inpaint);
    let offset = |x: usize, y: usize| ((y - p.rect.y) * p.rect.width + x - p.rect.x) * 4;
    for (x, y) in points {
        let i = offset(x, y);
        assert_ne!(
            &p.pixels[i..i + 4],
            &[63, 0, 255, 255],
            "original ink at ({x},{y})"
        );
    }
    for y in p.rect.y..p.rect.bottom() {
        for x in p.rect.x..p.rect.right() {
            if (BLOCK.x..BLOCK.right()).contains(&x) && (BLOCK.y..BLOCK.bottom()).contains(&y) {
                continue;
            }
            let i = offset(x, y);
            let j = (y * SIZE.0 as usize + x) * 4;
            assert_eq!(
                &p.pixels[i..i + 4],
                &baseline[j..j + 4],
                "padding at ({x},{y})"
            );
        }
    }
}

#[test]
fn ocr_large_textured_patch_preserves_surrounding_pixels() {
    let measure = std::env::var_os("OTTER_STRIP_BENCH").is_some();
    let size = if measure { (3840, 2160) } else { (260, 72) };
    let block = PixelRect {
        x: 2,
        y: 2,
        width: if measure { 1024 } else { 256 },
        height: 64,
    };
    let mut image = [255u8; 4].repeat(size.0 as usize * size.1 as usize);
    for y in 0..block.height + 4 {
        for x in 0..block.width + 4 {
            let i = (y * size.0 as usize + x) * 4;
            image[i..i + 3].fill(if (x + y) % 2 == 0 { 20 } else { 240 });
        }
    }
    let source = Pixels::from(image);
    // Cancel inside the photographic solver. A cancellation must never
    // silently return the frosted error fallback, even for a one-shot signal.
    let calls = std::cell::Cell::new(0);
    let cancelled = inpaint_block_cancellable(&source, size, block, false, &|| {
        calls.set(calls.get() + 1);
        calls.get() == 6
    });
    assert_eq!(cancelled.unwrap_err(), Error::Cancelled);
    for _ in 0..if measure { 5 } else { 1 } {
        let start = std::time::Instant::now();
        let patch = inpaint_block(&source, size, block, false).unwrap();
        if measure {
            eprintln!("ocr-patch={:?}", start.elapsed());
        }
        assert_eq!(patch.kind, BackdropKind::Inpaint);
        assert_eq!(&patch.pixels[..8], &source[..8]);
        assert_eq!(patch.rect.width, block.width + 4);
    }
}

#[test]
fn translation_inpaint_uses_fmm_for_photos_and_frosts_when_forced() {
    let checker = Pixels::from(fixture(
        |x, y| {
            if (x + y) % 2 == 0 {
                [20, 24, 35]
            } else {
                [240, 230, 220]
            }
        },
        181,
    ));
    let photo = inpaint_block(&checker, SIZE, BLOCK, false).unwrap();
    assert!(photo
        .pixels
        .chunks_exact(4)
        .all(|p| { p[3] == 181 && p[..3].iter().all(|&channel| channel <= p[3]) }));
    assert_eq!(photo.kind, BackdropKind::Inpaint);
    assert!(color::contrast(photo.ink, photo.background) >= 4.5);
    let uniform = Pixels::from(fixture(|_, _| [73, 105, 120], 255));
    let forced = inpaint_block(&uniform, SIZE, BLOCK, true).unwrap();
    assert_eq!(forced.kind, BackdropKind::FrostedScrim);
    assert!(color::contrast(forced.ink, forced.background) >= 4.5);
    let left_top = (photo.rect.y * SIZE.0 as usize + photo.rect.x) * 4;
    assert_eq!(&photo.pixels[..4], &checker[left_top..left_top + 4]);
}

#[test]
fn translation_color_fit_calibrates_weak_or_missing_ink() {
    for shade in 0..=255u8 {
        let bg = [shade; 3];
        let initial = [shade.saturating_sub(5); 3];
        let rgb = color::calibrate(initial, bg);
        assert!(color::contrast(rgb, bg) >= 4.5, "shade {shade}: {rgb:?}");
    }
    for color in [
        [11, 42, 92],
        [23, 181, 190],
        [139, 112, 104],
        [216, 112, 12],
    ] {
        assert!(super::color::contrast(super::color::calibrate(color, color), color) >= 4.5);
    }
}

#[test]
fn translation_layout_shrinks_and_wraps_chinese_but_centers_short_button_text() {
    let estimate = |s: &str| {
        let chars = s
            .chars()
            .map(|c| if c.is_ascii() { 0.54 } else { 1. })
            .sum::<f32>();
        move |em: f32, width: f32| {
            let lines = (chars * em / width).ceil().max(1.);
            Metrics {
                width: (chars * em).min(width),
                height: lines * em * 1.1,
                lines: lines as u32,
            }
        }
    };
    let box_ = PixelRect {
        x: 0,
        y: 0,
        width: 63,
        height: 42,
    };
    let size = layout::text_extent(box_);
    let short_measure = estimate("Run");
    let short = layout::fit(box_, 1, short_measure);
    let long_measure = estimate("请确认已经同步文件");
    let long = layout::fit(box_, 1, long_measure);
    assert!(short.fully_visible);
    assert_eq!(short.alignment, Alignment::Center);
    assert_eq!(long.alignment, Alignment::Paragraph);
    assert!(long.fully_visible && long.em < short.em);
    let measured = long_measure(long.em, size[0]);
    assert!(measured.lines > 1 && measured.width <= size[0] && measured.height <= size[1]);
}

#[test]
fn translation_layout_clips_at_physical_canvas_and_inpaint_admits_exact_stride() {
    assert_eq!(
        PixelRect::clipped([-1.2, 19.6, 12.9, 100.], SIZE),
        Some(PixelRect {
            x: 0,
            y: 19,
            width: 12,
            height: 41,
        })
    );
    assert!(PixelRect::clipped([0., f64::NAN, 10., 10.], SIZE).is_none());
    assert!(PixelRect::clipped([-3., 0., 2., 1.], SIZE).is_none());
    let malformed = Pixels::from(vec![0; 4]);
    assert_eq!(
        inpaint_block(&malformed, SIZE, BLOCK, false).unwrap_err(),
        Error::Geometry
    );
}
