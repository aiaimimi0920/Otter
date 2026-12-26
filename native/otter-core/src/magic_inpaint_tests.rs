use super::*;

fn make_bgra(size: (u32, u32), mut f: impl FnMut(usize, usize) -> [u8; 4]) -> Pixels {
    let mut v = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for y in 0..size.1 as usize {
        for x in 0..size.0 as usize {
            v.extend(f(x, y));
        }
    }
    Pixels::from(v)
}

fn psnr_region(clean: &[u8], out: &[u8], w: usize, rect: PixelRect) -> f64 {
    let mut mse = 0.0f64;
    let mut count = 0usize;
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            let i = (y * w + x) * 4;
            for c in 0..3 {
                let d = f64::from(clean[i + c]) - f64::from(out[i + c]);
                mse += d * d;
                count += 1;
            }
        }
    }
    mse /= count.max(1) as f64;
    if mse <= 1.0e-6 {
        99.0
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    }
}

#[test]
fn magic_inpaint_ui_fast_path_reconstructs_solid_and_linear_gradient() {
    let size = (120, 80);
    let clean = make_bgra(size, |x, y| {
        let r = (30 + x) as u8;
        let g = (40 + y) as u8;
        let b = (110 + (x + y) / 3) as u8;
        [b, g, r, 255]
    });
    let mut dirty = clean.to_vec();
    let target = PixelRect {
        x: 40,
        y: 25,
        width: 30,
        height: 18,
    };
    for y in target.y..target.bottom() {
        for x in target.x..target.right() {
            let i = (y * size.0 as usize + x) * 4;
            dirty[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
        }
    }
    let mut merged = dirty.clone();
    let patch = inpaint_region(
        &Pixels::from(dirty),
        size,
        &MaskShape::Rect(target),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    assert!(!patch.used_fmm);
    composite_patch(&mut merged, size.0 as usize, &patch);
    let score = psnr_region(&clean, &merged, size.0 as usize, target);
    assert!(
        score > 36.0,
        "expected high PSNR on linear gradient, got {score:.2}"
    );
}

#[test]
fn magic_inpaint_auto_continues_an_oblique_edge_in_both_directions() {
    let size = (80, 80);
    let target = PixelRect {
        x: 16,
        y: 16,
        width: 48,
        height: 48,
    };
    for transpose in [false, true] {
        let clean = make_bgra(size, |x, y| {
            let (u, v) = if transpose { (y, x) } else { (x, y) };
            if v < 30 + u / 4 {
                [168, 170, 80, 255]
            } else {
                [40, 52, 32, 255]
            }
        });
        let dirty = make_bgra(size, |x, y| {
            if (16..64).contains(&x) && (16..64).contains(&y) {
                [0, 0, 255, 255]
            } else {
                let i = (y * 80 + x) * 4;
                clean[i..i + 4].try_into().unwrap()
            }
        });
        let score = |engine| {
            let patch =
                inpaint_region(&dirty, size, &MaskShape::Rect(target), engine, || false).unwrap();
            let mut merged = dirty.to_vec();
            composite_patch(&mut merged, 80, &patch);
            for (i, p) in merged.chunks_exact(4).enumerate() {
                assert_eq!(p[3], 255);
                if !(16..64).contains(&(i % 80)) || !(16..64).contains(&(i / 80)) {
                    assert_eq!(p, &clean[4 * i..4 * i + 4]);
                }
            }
            psnr_region(&clean, &merged, 80, target)
        };
        let (auto, field) = (score(InpaintEngine::Auto), score(InpaintEngine::UiGradient));
        assert!(
            auto > 22. && auto > field + 4.,
            "transpose={transpose}: {auto} vs {field}"
        );
    }
}

#[test]
fn auto_recovers_two_axis_detail_without_sampling_the_erased_colours() {
    let size = (96, 96);
    let rect = PixelRect {
        x: 28,
        y: 28,
        width: 40,
        height: 40,
    };
    let patch = |mark, engine| {
        let input = make_bgra(size, |x, y| {
            if (28..68).contains(&x) && (28..68).contains(&y) {
                return mark;
            }
            let v = 100 + ((x * 17 + y * 13 + x * y * 3) % 37) as u8;
            [v, v, v, 255]
        });
        inpaint_region(&input, size, &MaskShape::Rect(rect), engine, || false).unwrap()
    };
    let red = [0, 0, 255, 255];
    let auto = patch(red, InpaintEngine::Auto);
    let other = patch([0, 255, 0, 255], InpaintEngine::Auto);
    assert!(auto.pixels[..] == other.pixels[..]);
    let field = patch(red, InpaintEngine::UiGradient);
    for (i, p) in auto.pixels.chunks_exact(4).enumerate() {
        let (x, y) = (i % auto.rect.width, i / auto.rect.width);
        if !(3..43).contains(&x) || !(3..43).contains(&y) {
            assert_eq!(p, [0; 4]);
        } else {
            assert_eq!(p[3], 255);
            assert_eq!(p[0], p[2]);
        }
    }
    for step in [4, auto.rect.width * 4] {
        let variation = |p: &InpaintPatch| {
            let mut sum = 0;
            for y in 9..37 {
                for x in 9..37 {
                    let i = (y * p.rect.width + x) * 4;
                    sum += usize::from(p.pixels[i].abs_diff(p.pixels[i - step]));
                }
            }
            sum
        };
        assert!(
            variation(&auto) > variation(&field),
            "step {step}: {} vs {}",
            variation(&auto),
            variation(&field)
        );
    }
    // Crossed horizontal/vertical streaks can have contrast on both axes.
    // Actual grain also changes the horizontal derivative from row to row.
    let detail = |p: &InpaintPatch| {
        let pitch = p.rect.width * 4;
        let slope = |i: usize| i32::from(p.pixels[i]) - i32::from(p.pixels[i - 4]);
        let mut total = 0;
        for y in 9..37 {
            for x in 9..37 {
                let i = y * pitch + x * 4;
                total += slope(i).abs_diff(slope(i - pitch));
            }
        }
        total
    };
    assert!(
        detail(&auto) > detail(&field) + 3 * 28 * 28,
        "{} vs {}",
        detail(&auto),
        detail(&field)
    );
}

#[test]
fn magic_inpaint_fmm_reconstructs_diagonal_stripes_and_freehand_brush() {
    let size = (128, 96);
    let clean = make_bgra(size, |x, y| {
        let stripe = ((x + y) / 8) % 2;
        if stripe == 0 {
            [40, 48, 60, 255]
        } else {
            [210, 200, 185, 255]
        }
    });
    let mut dirty = clean.to_vec();
    for y in 36..56 {
        for x in 50..74 {
            let i = (y * size.0 as usize + x) * 4;
            dirty[i..i + 4].copy_from_slice(&[20, 20, 235, 255]);
        }
    }
    let mut merged = dirty.clone();
    let patch = inpaint_region(
        &Pixels::from(dirty),
        size,
        &MaskShape::Brush {
            points: vec![[54.0, 46.0], [70.0, 46.0]],
            radius: 10.0,
        },
        InpaintEngine::TeleaFmm,
        || false,
    )
    .unwrap();
    assert!(patch.used_fmm);
    // An earlier edit in this stroke's bounding box but outside its brush must survive.
    let corner = (patch.rect.y * size.0 as usize + patch.rect.x) * 4;
    merged[corner..corner + 4].copy_from_slice(&[250, 1, 2, 255]);
    composite_patch(&mut merged, size.0 as usize, &patch);
    assert_eq!(&merged[corner..corner + 4], &[250, 1, 2, 255]);
    // Original red blotch center should be replaced with stripe continuation, not pure red.
    let center = (46 * size.0 as usize + 62) * 4;
    assert!(merged[center + 2] < 225 || merged[center] > 60);
    // Outside patch remains untouched.
    assert_eq!(&merged[0..4], &clean[0..4]);
}

#[test]
fn magic_inpaint_keeps_adjacent_ink_and_repaired_pixels_out_of_the_patch() {
    let size = (90, 48);
    let bg = [39, 24, 17, 255];
    let rect = PixelRect {
        x: 32,
        y: 12,
        width: 24,
        height: 24,
    };
    let source = make_bgra(size, |x, y| {
        if (32..56).contains(&x) && (12..36).contains(&y) {
            [50, 50, 239, 255]
        } else if (26..29).contains(&x) && (18..30).contains(&y) {
            [170, 156, 144, 255]
        } else {
            bg
        }
    });
    let patch = inpaint_region(
        &source,
        size,
        &MaskShape::Rect(rect),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    let mut flat = source.to_vec();
    let prior = (22 * 90 + 31) * 4;
    flat[prior..prior + 4].copy_from_slice(&[99, 131, 181, 255]);
    let mut expected = flat.clone();
    for y in 12..36 {
        for x in 32..56 {
            let i = (y * 90 + x) * 4;
            expected[i..i + 4].copy_from_slice(&bg);
        }
    }
    composite_patch(&mut flat, 90, &patch);
    assert_eq!(
        flat.chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count(),
        0
    );
}

#[test]
fn magic_inpaint_brush_continues_horizontal_bands_exactly() {
    let size = (80, 60);
    let clean = make_bgra(size, |_, y| [205, (y * 2 + (y % 7) * 8) as u8, 101, 255]);
    let mut dirty = clean.to_vec();
    for y in 24..36 {
        for x in 34..46 {
            let i = (y * 80 + x) * 4;
            dirty[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
        }
    }
    let patch = inpaint_region(
        &Pixels::from(dirty.clone()),
        size,
        &MaskShape::Brush {
            points: vec![[40., 30.]],
            radius: 12.,
        },
        InpaintEngine::TeleaFmm,
        || false,
    )
    .unwrap();
    composite_patch(&mut dirty, 80, &patch);
    assert_eq!(
        dirty
            .iter()
            .zip(clean.iter())
            .filter(|(a, b)| a != b)
            .count(),
        0
    );
}

#[test]
fn auto_preserves_vertical_dividers_and_grid_crossings_without_extending_stubs() {
    let size = (96, 64);
    for (name, x, vertical, horizontal, stub) in [
        ("divider", 12, true, false, false),
        ("divider near edge", 2, true, false, false),
        ("grid", 12, true, true, false),
        ("one sided", 12, false, true, true),
        ("short aligned ink", 12, false, false, true),
    ] {
        let target = PixelRect {
            x,
            y: 10,
            width: 84 - x,
            height: 44,
        };
        let paper = [235, 238, 245, 255];
        let stub_x = |x| stub && !horizontal && matches!(x, 10 | 11 | 84 | 85);
        let clean = make_bgra(size, |x, y| {
            if vertical && y == 7 && (53..60).contains(&x) {
                // A nearby tree connector crosses one end of a divider.
                [87, 94, 110, 255]
            } else if (vertical
                || (stub && ((8..10).contains(&y) || (!horizontal && (54..56).contains(&y)))))
                && matches!(x, 25 | 53 | 54)
            {
                [65, 72, 88, 255]
            } else if stub_x(x) && matches!(y, 25 | 26) {
                [65, 72, 88, 255]
            } else if horizontal && matches!(y, 16 | 17 | 32 | 48) {
                [155, 162, 176, 255]
            } else {
                paper
            }
        });
        let mut dirty = clean.to_vec();
        for y in target.y..target.bottom() {
            dirty[(y * 96 + target.x) * 4..(y * 96 + target.right()) * 4]
                .chunks_exact_mut(4)
                .for_each(|p| p.copy_from_slice(&[0, 0, 255, 255]));
        }
        let patch = inpaint_region(
            &Pixels::from(dirty.clone()),
            size,
            &MaskShape::Rect(target),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        composite_patch(&mut dirty, 96, &patch);
        let changed = dirty
            .chunks_exact(4)
            .zip(clean.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(changed, 0, "{name}");
        assert!(!patch.used_fmm, "{name}");
    }
}

#[test]
fn auto_band_shortcut_respects_alpha_explicit_engine_and_cancellation() {
    let size = (80, 80);
    let shape = MaskShape::Rect(PixelRect {
        x: 5,
        y: 5,
        width: 70,
        height: 70,
    });
    let stripes = |alpha| {
        make_bgra(size, |x, y| {
            if x == 40 && y == 40 {
                [0, 0, 0, alpha]
            } else if y % 2 == 0 {
                [25, 25, 25, 255]
            } else {
                [220, 220, 220, 255]
            }
        })
    };
    let opaque = stripes(255);
    let auto = inpaint_region(&opaque, size, &shape, InpaintEngine::Auto, || false).unwrap();
    assert!(!auto.used_fmm);
    let manual = inpaint_region(&opaque, size, &shape, InpaintEngine::TeleaFmm, || false).unwrap();
    assert!(manual.used_fmm);
    assert!(auto.pixels[..] == manual.pixels[..]);
    let transparent =
        inpaint_region(&stripes(96), size, &shape, InpaintEngine::Auto, || false).unwrap();
    assert_eq!(transparent.pixels[(38 * 76 + 38) * 4 + 3], 96);
    let calls = std::cell::Cell::new(0);
    let result = inpaint_region(&opaque, size, &shape, InpaintEngine::Auto, || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    });
    assert_eq!(result.unwrap_err(), InpaintError::Cancelled);
}

#[test]
fn auto_continues_bands_flush_with_each_canvas_edge() {
    let size = (40, 40);
    for (x, y) in [(0, 8), (24, 8), (8, 0), (8, 24)] {
        let target = PixelRect {
            x,
            y,
            width: 16,
            height: 16,
        };
        let clean = make_bgra(size, |i, j| {
            let v = if x == 8 { j } else { i } as u8;
            [100, v * 4, 25, 255]
        });
        let mut merged = clean.to_vec();
        for j in y..y + 16 {
            merged[(j * 40 + x) * 4..(j * 40 + x + 16) * 4].fill(255);
        }
        let patch = inpaint_region(
            &Pixels::from(merged.clone()),
            size,
            &MaskShape::Rect(target),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        composite_patch(&mut merged, 40, &patch);
        assert!(merged[..] == clean[..], "{target:?}");
    }
}

#[test]
fn magic_inpaint_rejects_a_selection_without_any_background() {
    let source = make_bgra((32, 32), |_, _| [0, 0, 255, 255]);
    let rect = PixelRect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    };
    assert_eq!(
        inpaint_region(
            &source,
            (32, 32),
            &MaskShape::Rect(rect),
            InpaintEngine::Auto,
            || false
        )
        .unwrap_err(),
        InpaintError::Geometry
    );
}

#[test]
fn magic_inpaint_rejects_oversized_or_invalid_masks_without_oom() {
    let size = (64, 64);
    let img = make_bgra(size, |_, _| [10, 20, 30, 255]);
    assert_eq!(
        inpaint_region(
            &img,
            size,
            &MaskShape::Rect(PixelRect {
                x: 60,
                y: 0,
                width: 10,
                height: 10,
            }),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap_err(),
        InpaintError::Geometry
    );
    assert_eq!(
        inpaint_region(
            &img,
            size,
            &MaskShape::Brush {
                points: vec![],
                radius: 8.0,
            },
            InpaintEngine::Auto,
            || false,
        )
        .unwrap_err(),
        InpaintError::Geometry
    );
    // Oversized patch rect (> MAX_PATCH_AREA) rejects cleanly with Budget error.
    let huge = PixelRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 1200,
    };
    let big_img = Pixels::from(vec![0u8; 1200 * 1200 * 4]);
    assert_eq!(
        inpaint_region(
            &big_img,
            (1200, 1200),
            &MaskShape::Rect(huge),
            InpaintEngine::Auto,
            || false
        )
        .unwrap_err(),
        InpaintError::Budget
    );
}
