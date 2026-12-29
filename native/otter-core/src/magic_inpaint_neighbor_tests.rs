//! A clipped neighbor must remain transparent in the edit layer, not just look unchanged.
use super::*;

#[test]
fn solid_mask_propagates_from_either_end_across_tiles() {
    let w = 1300;
    for seed in [0, w - 1] {
        let mut mask = vec![1; w * 3];
        let mut buf = [0, 0, 0, 255u8].repeat(w * 3);
        for y in 0..3 {
            let i = y * w + seed;
            mask[i] = 0;
            buf[i * 4..i * 4 + 3].fill(170);
        }
        run_fmm_tiled(&mut buf, w, 3, &mask, &|| false).unwrap();
        assert!(buf.chunks_exact(4).all(|p| p == [170, 170, 170, 255]));
    }
}

#[test]
fn tiled_checkerboard_preserves_known_pixels_and_fills_holes() {
    let (w, h) = (530, 519);
    let mask: Vec<u8> = (0..w * h).map(|i| ((i / w + i % w) % 2) as u8).collect();
    let mut buf = [80, 80, 80, 255u8].repeat(w * h);
    for (pixel, &hole) in buf.chunks_exact_mut(4).zip(&mask) {
        if hole != 0 {
            pixel[..3].fill(0);
        }
    }
    run_fmm_tiled(&mut buf, w, h, &mask, &|| false).unwrap();
    assert!(buf.chunks_exact(4).all(|p| p == [80, 80, 80, 255]));
}

#[test]
fn brush_keeps_crossing_table_rules_on_flat_paper() {
    let mut raw = [24, 24, 24, 255].repeat(112 * 80);
    for y in 0..80 {
        for x in 0..112 {
            if x == 50 || y == 42 {
                raw[(112 * y + x) * 4..][..3].fill(150);
            }
        }
    }
    let mut marked = raw.clone();
    for y in 34..48 {
        marked[(112 * y + 47) * 4..][..28].fill(255);
    }
    let patch = inpaint_region(
        &marked.clone().into(),
        (112, 80),
        &MaskShape::Brush {
            points: vec![[50., 40.]],
            radius: 12.,
        },
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    composite_patch(&mut marked, 112, &patch);
    assert_eq!(marked, raw);
}

#[test]
fn vertical_brush_does_not_drag_letter_crossbars_across_dark_or_light_paper() {
    for (paper, ink) in [(24, 255), (249, 18)] {
        let mut pixels = [paper, paper, paper, 255].repeat(112 * 72);
        for y in 24..47 {
            for x in 18..89 {
                if (matches!(y, 27 | 28 | 35 | 36 | 44) && x % 24 > 8) || x % 24 < 3 || x == 68 {
                    let i = (112 * y + x) * 4;
                    pixels[i..i + 3].fill(if x % 24 == 2 { 135 } else { ink });
                }
            }
        }
        let src = Pixels::from(pixels);
        for engine in [
            InpaintEngine::Auto,
            InpaintEngine::UiGradient,
            InpaintEngine::TeleaFmm,
        ] {
            let shape = MaskShape::Brush {
                points: vec![[80., 33.], [77., 49.]],
                radius: 12.,
            };
            let patch = inpaint_region(&src, (112, 72), &shape, engine, || false).unwrap();
            let mut out = src.to_vec();
            composite_patch(&mut out, 112, &patch);
            for y in 26..50 {
                for x in 71..88 {
                    assert_eq!(out[(112 * y + x) * 4], paper, "{engine:?} at {x},{y}");
                }
                assert_eq!(out[(112 * y + 62) * 4], src[(112 * y + 62) * 4]);
            }
        }
    }
}

fn line(paper: u8, ink: u8) -> Pixels {
    let mut raw = [paper, paper, paper, 255].repeat(96 * 44);
    for left in [14, 28, 42, 56] {
        for y in 14..29 {
            for x in 0..12 {
                if matches!(x, 0 | 11) || matches!(y, 14 | 21 | 28) {
                    let i = (y * 96 + left + x) * 4;
                    raw[i..i + 3].fill(ink);
                }
            }
        }
    }
    raw.into()
}

fn rectangle(x: usize, end: usize) -> MaskShape {
    MaskShape::Rect(PixelRect {
        x,
        y: 10,
        width: end - x,
        height: 23,
    })
}

#[test]
fn grazing_both_neighbors_keeps_their_ink_and_erases_the_middle() {
    for (paper, ink) in [(251, 24), (37, 235)] {
        let src = line(paper, ink);
        for (case, shape) in [
            ("box", rectangle(22, 60)),
            (
                "reverse brush",
                MaskShape::Brush {
                    points: vec![[48., 21.5], [34., 21.5]],
                    radius: 12.,
                },
            ),
        ] {
            for engine in [
                InpaintEngine::Auto,
                InpaintEngine::UiGradient,
                InpaintEngine::TeleaFmm,
            ] {
                let patch = inpaint_region(&src, (96, 44), &shape, engine, || false).unwrap();
                let mut rendered = src.to_vec();
                composite_patch(&mut rendered, 96, &patch);
                for y in 14..29 {
                    for x in 14..68 {
                        let i = (y * 96 + x) * 4;
                        if (28..54).contains(&x) {
                            assert_eq!(rendered[i], paper, "{case} {engine:?} target {x},{y}");
                        } else if src[i] == ink {
                            assert_eq!(rendered[i], ink, "{case} {engine:?} neighbor {x},{y}");
                        }
                    }
                    for x in [25, 56] {
                        let r = patch.rect;
                        assert_eq!(
                            patch.pixels[((y - r.y) * r.width + x - r.x) * 4 + 3],
                            0,
                            "{case} {engine:?} at {x},{y}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn antialiased_gutter_splits_neighbor_without_leaving_a_fringe_on_the_target() {
    let mut raw = line(251, 24).to_vec();
    for y in 14..29 {
        for x in [54, 55] {
            raw[(y * 96 + x) * 4..][..3].fill(162);
        }
    }
    let src = Pixels::from(raw);
    for shape in [
        rectangle(27, 60),
        MaskShape::Brush {
            points: vec![[38., 21.5], [48., 21.5]],
            radius: 12.,
        },
    ] {
        let patch = inpaint_region(&src, (96, 44), &shape, InpaintEngine::Auto, || false).unwrap();
        let mut out = src.to_vec();
        composite_patch(&mut out, 96, &patch);
        for y in 14..29 {
            assert_eq!(
                out[(y * 96 + 54) * 4],
                251,
                "target fringe {shape:?} row {y}"
            );
            let untouched = (y * 96 + 55) * 4..(y * 96 + 68) * 4;
            assert_eq!(out[untouched.clone()], src[untouched], "{shape:?} row {y}");
        }
    }
}

#[test]
fn square_glyphs_without_a_blank_column_keep_the_disconnected_side_stroke() {
    // The first glyph ends in a horizontal bar; the next starts with a short
    // detached radical, followed by a full-height stem beyond the selection.
    for reverse in [false, true] {
        let mut raw = vec![255; 96 * 44 * 4];
        let col = |x: usize| if reverse { 95 - x } else { x };
        for y in 15..29 {
            for x in 28..58 {
                let ink = match x {
                    28..=42 => matches!(y, 15 | 20 | 28) || matches!(x, 29 | 36),
                    43..=47 => (23..=25).contains(&y),
                    _ => matches!(x, 50 | 51) || matches!(y, 15 | 28),
                };
                if ink {
                    raw[(96 * y + col(x)) * 4..][..3].fill(32);
                }
            }
        }
        let src = Pixels::from(raw);
        let shape = if reverse {
            rectangle(48, 71)
        } else {
            rectangle(25, 48)
        };
        let patch = inpaint_region(&src, (96, 44), &shape, InpaintEngine::Auto, || false).unwrap();
        let mut out = src.to_vec();
        composite_patch(&mut out, 96, &patch);
        for y in 15..29 {
            for x in 28..58 {
                let i = (96 * y + col(x)) * 4;
                assert_eq!(
                    out[i],
                    if x < 43 { 255 } else { src[i] },
                    "reverse={reverse}, x={x}, y={y}"
                );
            }
        }
    }
}

#[test]
fn deliberate_partial_edits_are_not_suppressed_or_expanded() {
    let src = line(251, 24);
    for (name, shape, x, end) in [
        ("majority", rectangle(27, 65), 56, 65),
        ("one fragment", rectangle(55, 60), 56, 60),
    ] {
        let patch = inpaint_region(&src, (96, 44), &shape, InpaintEngine::Auto, || false).unwrap();
        let mut out = src.to_vec();
        composite_patch(&mut out, 96, &patch);
        assert_eq!(out[(21 * 96 + x) * 4], 251, "{name}");
        assert_eq!(out[(21 * 96 + end) * 4], 24, "{name} beyond mask");
    }
}
