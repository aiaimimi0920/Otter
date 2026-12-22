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
    let patch = inpaint_region(
        &Pixels::from(dirty),
        size,
        &MaskShape::Rect(target),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    assert!(!patch.used_fmm);
    let mut merged = clean.to_vec();
    composite_patch(&mut merged, size.0 as usize, &patch);
    let score = psnr_region(&clean, &merged, size.0 as usize, target);
    assert!(
        score > 36.0,
        "expected high PSNR on linear gradient, got {score:.2}"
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
    let mut merged = clean.to_vec();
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
