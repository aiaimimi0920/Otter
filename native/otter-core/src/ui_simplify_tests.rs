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
fn ui_simplify_covers_missed_glyphs_and_keeps_focus_band_seams_out_of_layout() {
    let size = (320, 160);
    let mut buf = vec![255; 320 * 160 * 4];
    let ink = [29, 25, 18, 255];
    // The first line straddles the extension of the focus edge, not the focus itself.
    for (x, y) in [(15, 45), (19, 68), (19, 91)] {
        for i in 0..12 {
            fill_rect(&mut buf, 320, x + i * 6, y, 2, 9, ink);
            fill_rect(&mut buf, 320, x + i * 6, y, 4, 2, ink);
        }
    }
    fill_rect(&mut buf, 320, 206, 22, 92, 106, [170, 90, 44, 255]);
    fill_rect(&mut buf, 320, 110, 58, 77, 32, [15, 222, 22, 255]);
    let focus = PixelRect {
        x: 106,
        y: 50,
        width: 85,
        height: 50,
    };
    let words = [(15, 45), (19, 68), (19, 91)].map(|(x, y)| OcrWordBox {
        rect: PixelRect {
            x,
            y,
            width: 70,
            height: 9,
        },
        text_height: 9,
    });
    let source = Pixels::from(buf.clone());
    for (name, boxes) in [
        ("no OCR", &words[..0]),
        ("partial", &words[..2]),
        ("complete", &words[..]),
    ] {
        let result = simplify(
            &source,
            size,
            focus,
            SimplifyScope::InvertFocus,
            SimplifyPalette::Auto,
            2,
            boxes,
            || false,
        )
        .unwrap();
        let mut out = buf.clone();
        for p in &result.patches {
            composite_patch(&mut out, 320, p);
        }
        assert_eq!(
            out.chunks_exact(4).filter(|p| *p == ink).count(),
            0,
            "{name}: residual glyphs"
        );
        assert_eq!(
            result.placeholders.len(),
            3,
            "{name}: {:?}",
            result.placeholders
        );
        assert!(
            result
                .placeholders
                .iter()
                .all(|p| p.kind == PlaceholderKind::BodyBar && p.rect.x == 15),
            "{name}: {:?}",
            result.placeholders
        );
        for y in 0..160 {
            assert_eq!(
                &out[(y * 320 + 100) * 4..(y + 1) * 320 * 4],
                &buf[(y * 320 + 100) * 4..(y + 1) * 320 * 4],
                "{name}: unrelated panel changed"
            );
        }
        let mut replay = buf.clone();
        for p in render_placeholders(
            &source,
            size,
            focus,
            SimplifyScope::InvertFocus,
            &result.placeholders,
        )
        .unwrap()
        {
            composite_patch(&mut replay, 320, &p);
        }
        assert!(replay == out, "{name}: history differs");
    }
}

#[test]
fn ui_simplify_keeps_avatar_separate_and_removes_detached_underscore_at_every_grain() {
    let mut buf = vec![255; 180 * 80 * 4];
    let ink = [21, 35, 50, 255];
    fill_rect(&mut buf, 180, 14, 20, 22, 22, [230, 137, 30, 255]);
    for start in [46, 77] {
        for x in (start..start + 23).step_by(6) {
            fill_rect(&mut buf, 180, x, 28, 2, 9, ink);
        }
    }
    fill_rect(&mut buf, 180, 68, 38, 6, 1, ink);
    let src = Pixels::from(buf.clone());
    let label = OcrWordBox {
        rect: PixelRect {
            x: 19,
            y: 28,
            width: 13,
            height: 9,
        },
        text_height: 9,
    };
    for grain in 1..=3 {
        let res = simplify(
            &src,
            (180, 80),
            PixelRect {
                x: 0,
                y: 0,
                width: 180,
                height: 80,
            },
            SimplifyScope::Region,
            SimplifyPalette::Auto,
            grain,
            &[label],
            || false,
        )
        .unwrap();
        let mut out = buf.clone();
        for p in &res.patches {
            composite_patch(&mut out, 180, p);
        }
        assert_eq!(
            out.chunks_exact(4).filter(|px| *px == ink).count(),
            0,
            "grain={grain}"
        );
        assert!(
            res.placeholders
                .iter()
                .any(|p| p.kind == PlaceholderKind::Circle && p.rect.x == 14),
            "grain={grain}: {:?}",
            res.placeholders
        );
    }
}

#[test]
fn ui_simplify_clips_crossing_words_and_replays_all_palettes_and_granularities() {
    let mut buf = vec![255; 192 * 64 * 4];
    let text = PixelRect {
        x: 28,
        y: 19,
        width: 124,
        height: 13,
    };
    let target = PixelRect {
        x: 60,
        y: 10,
        width: 60,
        height: 32,
    };
    fill_rect(
        &mut buf,
        192,
        text.x,
        text.y,
        text.width,
        text.height,
        [21, 31, 51, 255],
    );
    let source = Pixels::from(buf.clone());
    for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
        for palette in SimplifyPalette::ALL {
            for grain in 1..=3 {
                let case = format!("{scope:?} {palette:?} {grain}");
                let res = simplify(
                    &source,
                    (192, 64),
                    target,
                    scope,
                    palette,
                    grain,
                    &[OcrWordBox {
                        rect: text,
                        text_height: 13,
                    }],
                    || false,
                )
                .unwrap();
                let mut out = buf.clone();
                for p in &res.patches {
                    composite_patch(&mut out, 192, p);
                }
                for x in text.x..text.right() {
                    let i = (24 * 192 + x) * 4;
                    assert_eq!(
                        out[i..i + 4] != buf[i..i + 4],
                        (60..120).contains(&x) == (scope == SimplifyScope::Region),
                        "{case} x={x}"
                    );
                }
                let mut replay = buf.clone();
                for p in render_placeholders(&source, (192, 64), target, scope, &res.placeholders)
                    .unwrap()
                {
                    composite_patch(&mut replay, 192, &p);
                }
                assert!(replay == out, "{case} replay");
            }
        }
    }
}

#[test]
fn ui_simplify_keeps_nested_badges_and_adjacent_text_distinct() {
    let size = (264, 120);
    let mut buf = vec![255; 264 * 120 * 4];
    fill_rect(&mut buf, 264, 12, 10, 238, 96, [91, 46, 30, 255]);
    fill_rect(&mut buf, 264, 34, 34, 72, 24, [76, 43, 207, 255]);
    let edge = [0, 206, 255, 255];
    fill_rect(&mut buf, 264, 39, 33, 62, 1, edge);
    fill_rect(&mut buf, 264, 12, 81, 238, 1, edge);
    let words = [(48, 46), (120, 67)].map(|(x, width)| OcrWordBox {
        rect: PixelRect {
            x,
            y: 40,
            width,
            height: 11,
        },
        text_height: 11,
    });
    let source = Pixels::from(buf.clone());
    let target = PixelRect {
        x: 0,
        y: 0,
        width: 264,
        height: 120,
    };
    let result = simplify(
        &source,
        size,
        target,
        SimplifyScope::Region,
        SimplifyPalette::Auto,
        2,
        &words,
        || false,
    )
    .unwrap();
    assert_eq!(result.placeholders.len(), 2, "{:?}", result.placeholders);
    assert!(result
        .placeholders
        .iter()
        .any(|p| p.kind == PlaceholderKind::RoundedPill && p.rect.width == 72));
    for p in &result.patches {
        composite_patch(&mut buf, 264, p);
    }
    assert_eq!(
        buf.chunks_exact(4).filter(|px| *px == edge).count(),
        238,
        "button outline must disappear, structural rule must survive"
    );
}

#[test]
fn ui_simplify_does_not_merge_a_heading_into_a_nearby_button() {
    let mut buf = vec![255; 240 * 80 * 4];
    fill_rect(&mut buf, 240, 142, 19, 84, 32, [214, 94, 32, 255]);
    let words = [(16, 104), (152, 60)].map(|(x, width)| OcrWordBox {
        rect: PixelRect {
            x,
            y: 24,
            width,
            height: 20,
        },
        text_height: 20,
    });
    let result = simplify(
        &Pixels::from(buf),
        (240, 80),
        PixelRect {
            x: 0,
            y: 0,
            width: 240,
            height: 80,
        },
        SimplifyScope::Region,
        SimplifyPalette::Auto,
        2,
        &words,
        || false,
    )
    .unwrap();
    assert_eq!(result.placeholders.len(), 2, "{:?}", result.placeholders);
    assert!(result
        .placeholders
        .iter()
        .any(|p| p.kind == PlaceholderKind::RoundedPill && p.rect.x == 142));
    assert!(result.placeholders.iter().any(|p| p.rect.right() == 120));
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
