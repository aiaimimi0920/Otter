use super::*;
use crate::magic_inpaint::composite_patch;

fn fill_rect(buf: &mut [u8], w: usize, x: usize, y: usize, rw: usize, rh: usize, bgra: [u8; 4]) {
    for yy in y..(y + rh) {
        for xx in x..(x + rw) {
            let i = (yy * w + xx) * 4;
            buf[i..i + 4].copy_from_slice(&bgra);
        }
    }
}

#[test]
fn ui_simplify_preserves_containers_hairlines_and_classifies_elements() {
    let size = (240u32, 140u32);
    let w = size.0 as usize;
    let mut buf = vec![0u8; w * size.1 as usize * 4];
    // Left dark sidebar + right light card + 1 px vertical divider at x = 80.
    fill_rect(&mut buf, w, 0, 0, 80, 140, [30, 24, 18, 255]);
    fill_rect(&mut buf, w, 80, 0, 1, 140, [140, 136, 130, 255]);
    fill_rect(&mut buf, w, 81, 0, 159, 140, [248, 246, 242, 255]);
    // 1 px horizontal header divider inside right card at y = 36.
    fill_rect(&mut buf, w, 81, 36, 159, 1, [195, 192, 186, 255]);

    // Circular avatar inside right card (28x28).
    let (acx, acy, ar) = (108i32, 68i32, 13i32);
    for y in 52..84 {
        for x in 92..124 {
            let dx = x as i32 - acx;
            let dy = y as i32 - acy;
            if dx * dx + dy * dy <= ar * ar {
                let i = (y * w + x) * 4;
                buf[i..i + 4].copy_from_slice(&[200, 110, 40, 255]);
            }
        }
    }
    // Solid saturated accent button pill (64x24) encapsulating an OCR word.
    fill_rect(&mut buf, w, 150, 96, 64, 24, [230, 120, 40, 255]);

    // OCR boxes: two slightly misaligned body words (±2 px) + title + button label.
    let ocr = vec![
        OcrWordBox {
            rect: PixelRect {
                x: 100,
                y: 12,
                width: 90,
                height: 18,
            },
            text_height: 24,
        },
        OcrWordBox {
            rect: PixelRect {
                x: 132,
                y: 56,
                width: 48,
                height: 11,
            },
            text_height: 11,
        },
        OcrWordBox {
            rect: PixelRect {
                x: 135,
                y: 74,
                width: 52,
                height: 11,
            },
            text_height: 11,
        },
        OcrWordBox {
            rect: PixelRect {
                x: 164,
                y: 102,
                width: 34,
                height: 11,
            },
            text_height: 11,
        },
    ];

    let source = Pixels::from(buf.clone());
    let target = PixelRect {
        x: 0,
        y: 0,
        width: 240,
        height: 140,
    };
    let result = simplify(
        &source,
        size,
        target,
        SimplifyScope::Region,
        SimplifyPalette::Auto,
        2,
        &ocr,
        || false,
    )
    .unwrap();

    assert!(result
        .placeholders
        .iter()
        .any(|p| p.kind == PlaceholderKind::TitleBar));
    assert!(
        result
            .placeholders
            .iter()
            .any(|p| p.kind == PlaceholderKind::Circle),
        "expected Circle, got: {:?}",
        result.placeholders
    );
    assert!(result
        .placeholders
        .iter()
        .any(|p| p.kind == PlaceholderKind::RoundedPill));
    // Verify the two body lines snapped within ±4 px to the same column x.
    let body_xs: Vec<usize> = result
        .placeholders
        .iter()
        .filter(|p| p.kind == PlaceholderKind::BodyBar)
        .map(|p| p.rect.x)
        .collect();
    assert_eq!(
        body_xs.len(),
        2,
        "button label should merge into RoundedPill"
    );
    assert_eq!(
        body_xs[0], body_xs[1],
        "sibling body lines should column-snap"
    );

    let mut out = buf.clone();
    for p in &result.patches {
        composite_patch(&mut out, w, p);
    }
    // 1 px vertical sidebar divider at x = 80 and horizontal header divider at y = 36 must survive intact.
    for y in [10, 60, 120] {
        let i = (y * w + 80) * 4;
        assert_eq!(&out[i..i + 4], &[140, 136, 130, 255]);
    }
    let hy = (36 * w + 150) * 4;
    assert_eq!(&out[hy..hy + 4], &[195, 192, 186, 255]);
    // Authentic dark sidebar vs light card backgrounds untouched.
    assert_eq!(
        &out[(100 * w + 20) * 4..(100 * w + 20) * 4 + 4],
        &[30, 24, 18, 255]
    );
}

#[test]
fn ui_simplify_invert_focus_preserves_every_pixel_inside_focus_rect() {
    let size = (160u32, 120u32);
    let w = size.0 as usize;
    let mut buf = vec![0u8; w * size.1 as usize * 4];
    fill_rect(&mut buf, w, 0, 0, 160, 120, [245, 245, 245, 255]);
    fill_rect(&mut buf, w, 50, 40, 60, 40, [10, 220, 140, 255]);
    let focus = PixelRect {
        x: 50,
        y: 40,
        width: 60,
        height: 40,
    };
    let bands = simplify_invert_bands(size, focus);
    assert_eq!(bands.len(), 4);

    let ocr = vec![
        OcrWordBox {
            rect: PixelRect {
                x: 10,
                y: 10,
                width: 60,
                height: 14,
            },
            text_height: 14,
        },
        // Crosses focus rect: must be excluded and never touch focus pixels.
        OcrWordBox {
            rect: PixelRect {
                x: 40,
                y: 50,
                width: 40,
                height: 14,
            },
            text_height: 14,
        },
    ];
    let source = Pixels::from(buf.clone());
    let result = simplify(
        &source,
        size,
        focus,
        SimplifyScope::InvertFocus,
        SimplifyPalette::Light,
        2,
        &ocr,
        || false,
    )
    .unwrap();
    let mut out = buf.clone();
    let prior = (7 * w + 135) * 4;
    out[prior..prior + 4].copy_from_slice(&[250, 1, 2, 255]);
    for p in &result.patches {
        composite_patch(&mut out, w, p);
    }
    assert_eq!(&out[prior..prior + 4], &[250, 1, 2, 255]);
    for y in focus.y..focus.bottom() {
        for x in focus.x..focus.right() {
            let i = (y * w + x) * 4;
            assert_eq!(
                &out[i..i + 4],
                &buf[i..i + 4],
                "focus pixel ({x},{y}) mutated"
            );
        }
    }
}
