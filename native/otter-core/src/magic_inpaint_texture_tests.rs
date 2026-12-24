//! Texture eligibility, deterministic donor selection and guide reconstruction.
use super::super::{inpaint_region, InpaintEngine, MaskShape, PixelRect, Pixels};
use super::{best_tile, total, Tile};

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
        assert_eq!(super::eligible(&data, rect, target), expected, "{case}");
        data[3] = 254;
        assert!(!super::eligible(&data, rect, target), "alpha: {case}");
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
