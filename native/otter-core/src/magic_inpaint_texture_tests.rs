//! Texture eligibility, deterministic donor selection and guide reconstruction.
use super::super::{inpaint_region, InpaintEngine, MaskShape, PixelRect, Pixels};
use super::{best_tile, total, Tile};

#[test]
fn moving_a_gap_over_a_dark_band_keeps_the_band_between_bright_faces() {
    for flip in [false, true] {
        for start in [22, 26] {
            let target = PixelRect {
                x: if flip { start } else { 24 },
                y: if flip { 24 } else { start },
                width: 108,
                height: 108,
            };
            let mut data = Vec::new();
            for y in 0..156 {
                for x in 0..156 {
                    let (u, v) = if flip { (y, x) } else { (x, y) };
                    let grain = ((u * 17 + v * 13 + u * v * 3) % 31) as u8;
                    let value = if (target.x..target.right()).contains(&x)
                        && (target.y..target.bottom()).contains(&y)
                    {
                        255
                    } else if (44 + u / 4..78 + u / 4).contains(&v) {
                        20 + grain + (u / 4) as u8
                    } else if v < 42 {
                        225
                    } else {
                        205 + grain
                    };
                    data.extend([value, value, value, 255]);
                }
            }
            let patch = inpaint_region(
                &Pixels::from(data),
                (156, 156),
                &MaskShape::Rect(target),
                InpaintEngine::Auto,
                || false,
            )
            .unwrap();
            for v in [38, 69, 92, 116] {
                let mean = (56..100)
                    .map(|u| {
                        let (x, y) = if flip { (v, u) } else { (u, v) };
                        let i = ((y - patch.rect.y) * patch.rect.width + x - patch.rect.x) * 4;
                        usize::from(patch.pixels[i])
                    })
                    .sum::<usize>()
                    / 44;
                assert!(
                    if (69..=92).contains(&v) {
                        mean < 110
                    } else {
                        mean > 170
                    },
                    "flip={flip}, start={start}, v={v}: {mean}"
                );
            }
        }
    }
}

#[test]
fn shared_fine_lines_cross_a_large_textured_gap_without_stamps() {
    for flip in [false, true] {
        let target = PixelRect {
            x: 24,
            y: 24,
            width: 109,
            height: 103,
        };
        let mut data = Vec::new();
        for y in 0..156 {
            for x in 0..156 {
                let v = if flip { x } else { y };
                let grain = ((x * 17 + y * 13 + x * y * 3) % 31) as u8;
                let value = match v {
                    68..=75 | 77 => 170,
                    76 | 78..=85 => 88,
                    ..68 => 155 + grain,
                    _ => 73 + grain,
                };
                if (24..133).contains(&x) && (24..127).contains(&y) {
                    data.extend([0, 0, 255, 255]);
                } else {
                    data.extend([value, value, value, 255]);
                }
            }
        }
        let patch = inpaint_region(
            &Pixels::from(data),
            (156, 156),
            &MaskShape::Rect(target),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        let span = if flip { target.height } else { target.width };
        for (v, expected) in [(75, 170), (76, 88), (77, 170), (78, 88)] {
            for u in 24..24 + span {
                let (x, y) = if flip { (v, u) } else { (u, v) };
                let i = ((y - patch.rect.y) * patch.rect.width + x - patch.rect.x) * 4;
                assert_eq!(
                    &patch.pixels[i..i + 4],
                    &[expected, expected, expected, 255],
                    "flip={flip}, {x}/{y}"
                );
            }
        }
    }
}

#[test]
fn fine_lines_require_two_quiet_faces_with_matching_polarity() {
    let target = PixelRect {
        x: 3,
        y: 3,
        width: 97,
        height: 16,
    };
    let pitch = (target.width + 6) * 4;
    for case in ["opposite", "single", "noisy", "short", "matching"] {
        let mut pixels = vec![123; (target.height + 6) * pitch];
        for y in 0..target.height {
            let row = (y + 3) * pitch;
            let value = if y < 8 { 90 } else { 140 };
            let far = match case {
                "opposite" => 230 - value,
                "single" => 90,
                _ => value + 10,
            };
            pixels[row..row + 12].fill(value);
            pixels[row + pitch - 12..row + pitch].fill(far);
            if case == "noisy" || (case == "short" && !(6..11).contains(&y)) {
                pixels[row + pitch - 4] = 0;
            }
        }
        let before = pixels.clone();
        super::align_lines(
            &mut pixels,
            3 * pitch + 12,
            pitch,
            target,
            super::Projection::Horizontal,
        );
        if case != "matching" {
            assert_eq!(pixels, before, "{case}");
            continue;
        }
        for (y, row) in pixels.chunks_exact(pitch).enumerate() {
            let original = &before[y * pitch..][..pitch];
            assert_eq!(row[..12], original[..12]);
            assert_eq!(row[pitch - 12..], original[pitch - 12..]);
            assert!(row[12..pitch - 12].chunks_exact(4).all(|p| p[3] == 123));
            if y == 10 || y == 11 {
                let v = if y == 10 { 95 } else { 145 };
                assert_eq!(&row[51 * 4..][..3], &[v; 3]);
            }
        }
    }
}

#[test]
fn jitter_keeps_every_pixel_in_reach_even_for_partial_cells() {
    for len in 16..=super::MAX_SIDE {
        for x in 0..len {
            // One nominal centre must cover x for every possible shift, so the
            // same tile covers (x,y) even when both offsets vary independently.
            let covered = (0..len).step_by(super::STEP).any(|pos| {
                (0..3).all(|bits| super::shifted(pos, len, bits).abs_diff(x) <= super::R)
            });
            assert!(covered, "gap at {x} of {len}");
        }
    }
}

#[test]
fn large_texture_requires_support_around_the_gap() {
    for (w, h, flat_top, flat_right, spike, expected) in [
        (97, 49, false, false, false, true),
        (49, 128, false, true, false, true),
        (128, 128, true, false, false, true),
        (128, 128, true, true, false, false),
        (97, 49, true, false, true, false),
        (49, 128, false, true, true, false),
        (96, 96, true, false, true, true),
        (129, 49, false, false, false, false),
        (49, 129, false, false, false, false),
    ] {
        let target = PixelRect {
            x: 3,
            y: 3,
            width: w,
            height: h,
        };
        let rect = target.padded(3, (w + 6, h + 6));
        let mut data = Vec::new();
        for y in 0..rect.height {
            for x in 0..rect.width {
                let v = if spike && x == 2 && y == 12 {
                    0
                } else if (flat_top && y == 2) || (flat_right && x == target.right()) {
                    128
                } else {
                    112 + ((x * 17 + y * 13) % 31) as u8
                };
                data.extend([v, v, v, 255]);
            }
        }
        let case = format!("{w}x{h}: top={flat_top} right={flat_right} spike={spike}");
        assert_eq!(
            super::detect(&data, rect, target).is_some(),
            expected,
            "{case}"
        );
        data[3] = 254;
        assert!(
            super::detect(&data, rect, target).is_none(),
            "alpha: {case}"
        );
    }
}

#[test]
fn search_matches_scalar_cost_and_keeps_ties_across_batches() {
    let guide = [128; 5 * 5 * 4];
    let target = super::samples(&guide, 12 * 4, 5);
    let mut tiles = Vec::new();
    for x in 0..96 {
        let mut samples = target;
        for (i, pair) in samples[..26].chunks_exact_mut(2).enumerate() {
            let delta = (16 + (x * 53 + i * 71) % 112) as u8;
            pair.copy_from_slice(&[128 - delta, 128 + delta]);
        }
        samples[26] = if x % 2 == 0 { 127 } else { 129 };
        if x == 4 || x == 80 {
            samples[..27].fill(if x == 4 { 129 } else { 127 });
        }
        let scalar: usize = samples[..27]
            .iter()
            .map(|v| usize::from(v.abs_diff(128)))
            .sum();
        assert_eq!(super::difference(&samples, &target), scalar, "x={x}");
        tiles.push(Tile {
            x: x as u32,
            y: 4,
            total: total(&samples),
            samples,
            uses: 0,
        });
    }
    tiles.sort_unstable_by_key(|t| t.total);
    // The darker match is visited first. The equally distant brighter match
    // has the lower source offset and must still be considered.
    assert_eq!(
        best_tile(96, &mut tiles, &guide, 5, 48, [0, 0]),
        Some((4 * 96 + 4) * 4)
    );
}

#[test]
fn equally_good_donors_rotate_but_a_mismatched_tile_is_never_forced() {
    let tile = |x, value| {
        let mut samples = [0; 32];
        samples[..27].fill(value);
        Tile {
            x,
            y: 4,
            samples,
            total: total(&samples),
            uses: 0,
        }
    };
    // An unstable sort can put equal sums in reverse raster order.
    let mut tiles = [tile(12, 100), tile(4, 100), tile(20, 180)];
    let guide = [100; 5 * 5 * 4];
    for x in [4, 12, 4, 12] {
        assert_eq!(
            best_tile(24, &mut tiles, &guide, 5, 12 * 4, [0, 0]),
            Some((4 * 24 + x) * 4)
        );
    }
    assert_eq!(
        best_tile(24, &mut tiles[2..], &guide, 5, 12 * 4, [0, 0]),
        None
    );
    assert_eq!(tiles.map(|tile| tile.uses), [2, 2, 0]);
}

#[test]
fn texture_follows_immediate_border_not_a_distant_shadow() {
    let target = PixelRect {
        x: 28,
        y: 28,
        width: 40,
        height: 40,
    };
    let mut data = Vec::new();
    for y in 0..96 {
        for x in 0..96 {
            let grain = ((x * 17 + y * 13 + x * y * 3) % 31) as u8;
            let shadow = (22..25).contains(&y) && (32..64).contains(&x);
            let value = if shadow { 36 } else { 114 } + grain;
            if (28..68).contains(&x) && (28..68).contains(&y) {
                data.extend([0, 0, 255, 255]);
            } else {
                data.extend([value, value, value, 255]);
            }
        }
    }
    let patch = inpaint_region(
        &Pixels::from(data),
        (96, 96),
        &MaskShape::Rect(target),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    let sample =
        |x: usize, y: usize| patch.pixels[((y + 3) * patch.rect.width + x + 3) * 4] as usize;
    let mut error = 0;
    let mut detail = 0;
    for y in 0..40 {
        for x in 0..40 {
            let value = sample(x, y);
            error += value.abs_diff(129);
            if x > 0 && y > 0 {
                detail += value.abs_diff(sample(x - 1, y)) + value.abs_diff(sample(x, y - 1));
            }
        }
    }
    assert!(error < 40 * 40 * 13, "shadow leaked into texture: {error}");
    assert!(detail > 2 * 39 * 39 * 3, "lost grain: {detail}");
}
