//! Undo/Redo and patch-hydration tests for non-destructive Magic Eraser & Simplify layers.
use super::*;

#[test]
fn refill_uses_neighbor_pitch_for_a_short_or_fragmented_square_glyph() {
    // The middle glyph is only two horizontal bars; neither the height of the
    // erased ink nor the left edge of the loose selection gives its cell.
    for (pitch, first, index) in [(24, 16, 3), (18, 9, 0), (20, 11, 6)] {
        let mut raw = [24, 24, 24, 255].repeat(208 * 68);
        for n in 0..7 {
            for y in 1..pitch {
                for x in 1..pitch {
                    let bar = (4..6).contains(&y) || (pitch - 5..pitch - 3).contains(&y);
                    if bar || n != index && (x == 3 || x == pitch / 2 || y == pitch / 2) {
                        raw[((20 + y) * 208 + first + n * pitch + x) * 4..][..3].fill(255);
                    }
                }
            }
        }
        let source = Pixels::from(raw);
        let x = first + index * pitch;
        let r = PixelRect {
            x,
            y: 16,
            width: pitch,
            height: pitch + 8,
        };
        let patch = inpaint_region(
            &source,
            (208, 68),
            &MaskShape::Rect(r),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        let layer = InpaintLayer::from_magic(
            MagicEraserMode::Rect,
            InpaintEngine::Auto,
            24.,
            Some(r),
            vec![],
            patch,
        );
        let mut editor = Editor::default();
        let points = vec![
            Point {
                x: x as f32,
                y: 16.,
            },
            Point {
                x: r.right() as f32,
                y: r.bottom() as f32,
            },
        ];
        assert!(editor
            .commit_inpaint(Tool::MagicEraser, points, layer)
            .unwrap());
        let hint = editor
            .refill_hint(&source, (208, 68))
            .expect("use the full line, not just two bars");
        assert_eq!(hint.font_size, pitch as f32);
        assert!((hint.baseline.x - x as f32).abs() <= 0.5, "{hint:?}");
        assert_eq!(hint.color, Color(255, 255, 255));
    }
}
use crate::tool_profiles::inpaint::MagicEraserMode;
use otter_core::{
    magic_inpaint::{inpaint_region, InpaintEngine, MaskShape},
    translation_block_layout::PixelRect,
    ui_simplify::{simplify, OcrWordBox, SimplifyPalette, SimplifyScope},
};

#[test]
fn refill_estimates_only_one_opaque_line_in_the_last_rectangular_repair() {
    for (case, ink, paper, expected) in [
        (
            "blue number",
            [100, 55, 22, 255],
            246,
            Some(Color(22, 55, 100)),
        ),
        (
            "light number",
            [252, 230, 210, 255],
            34,
            Some(Color(210, 230, 252)),
        ),
        ("transparent", [20, 30, 40, 170], 246, None),
        ("blank", [246, 246, 246, 255], 246, None),
        ("solid", [20, 30, 40, 255], 246, None),
        ("two lines", [20, 30, 40, 255], 246, None),
    ] {
        let rect = PixelRect {
            x: 8,
            y: 6,
            width: 28,
            height: 32,
        };
        let mut raw = [paper, paper, paper, 255].repeat(48 * 48);
        for x in 0..48 {
            raw[(25 * 48 + x) * 4..][..4].copy_from_slice(&[138, 146, 150, 255]);
        }
        for y in 10..22 {
            for x in 12..29 {
                if case == "solid"
                    || (x < 19 || x >= 22)
                        && (matches!(x, 12 | 18 | 22 | 28) || matches!(y, 10 | 16 | 21))
                {
                    raw[(y * 48 + x) * 4..][..4].copy_from_slice(&ink);
                    if case == "two lines" {
                        raw[((y + 16) * 48 + x) * 4..][..4].copy_from_slice(&ink);
                    }
                }
            }
        }
        let pixels = Pixels::from(raw);
        let patch = inpaint_region(
            &pixels,
            (48, 48),
            &MaskShape::Rect(rect),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        let layer = InpaintLayer::from_magic(
            MagicEraserMode::Rect,
            InpaintEngine::Auto,
            20.,
            Some(rect),
            vec![],
            patch,
        );
        let mut editor = Editor::default();
        let pts = vec![Point { x: 8., y: 6. }, Point { x: 36., y: 38. }];
        assert!(editor
            .commit_inpaint(Tool::MagicEraser, pts.clone(), layer.clone())
            .unwrap());
        assert_eq!(
            editor.refill_hint(&pixels, (48, 48)),
            expected.map(|color| RefillHint {
                color,
                grid_bold: None,
                font_size: 16.,
                baseline: Point { x: 11., y: 22. }
            }),
            "{case}"
        );
        assert!(editor.refill_hint(&pixels, (47, 48)).is_none());
        assert!(editor.undo());
        assert!(editor.refill_hint(&pixels, (48, 48)).is_none());
        assert!(editor.redo());
        assert_eq!(
            editor.refill_hint(&pixels, (48, 48)).is_some(),
            expected.is_some()
        );
        let id =
            scene_tree::SceneNodeId::Annotation(editor.elements()[0].annotation_id().to_owned());
        assert!(editor.toggle_scene_node_visible(&id).unwrap());
        assert!(editor.refill_hint(&pixels, (48, 48)).is_none());
        assert!(editor.toggle_scene_node_visible(&id).unwrap());
        assert!(editor.toggle_scene_node_locked(&id).unwrap());
        assert!(editor.refill_hint(&pixels, (48, 48)).is_none());
        assert!(editor.toggle_scene_node_locked(&id).unwrap());
        let mut brush = layer;
        if let InpaintSpec::MagicEraser { mode, .. } = &mut brush.spec {
            *mode = MagicEraserMode::Brush;
        }
        assert!(editor
            .commit_inpaint(Tool::MagicEraser, pts, brush)
            .unwrap());
        assert!(editor.refill_hint(&pixels, (48, 48)).is_none());
    }
}

#[test]
fn editor_inpaint_undo_redo_and_hydrate_preserve_base_storage() {
    let size = (64u32, 48u32);
    let mut base_vec = vec![240u8; 64 * 48 * 4];
    for y in 12..24 {
        for x in 16..36 {
            let i = (y * 64 + x) * 4;
            base_vec[i..i + 4].copy_from_slice(&[20, 40, 220, 255]);
        }
    }
    let base = Pixels::from(base_vec);
    let mut editor = Editor::with_layers(crate::erase_layers::Layers {
        annotation_size: None,
        size,
        base: base.clone(),
        annotations: None,
    })
    .unwrap();

    let rect = PixelRect {
        x: 16,
        y: 12,
        width: 20,
        height: 12,
    };
    let patch = inpaint_region(
        &base,
        size,
        &MaskShape::Rect(rect),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    let layer = InpaintLayer::from_magic(
        MagicEraserMode::Rect,
        InpaintEngine::Auto,
        24.0,
        Some(rect),
        Vec::new(),
        patch,
    );
    assert!(editor
        .commit_inpaint(
            Tool::MagicEraser,
            vec![Point { x: 16.0, y: 12.0 }, Point { x: 36.0, y: 24.0 }],
            layer,
        )
        .unwrap());
    assert_eq!(editor.elements().len(), 1);
    assert!(crate::editor::is_privacy_redaction(&editor.elements()[0]));
    assert!(editor.layers().unwrap().base.same_storage(&base));

    assert!(editor.undo());
    assert!(editor.elements().is_empty());
    // An empty Simplify selection must not record an invisible edit or discard redo.
    let empty = InpaintLayer::from_simplify(
        SimplifyScope::Region,
        SimplifyPalette::Auto,
        2,
        rect,
        vec![],
        vec![],
    );
    assert!(!editor
        .commit_inpaint(
            Tool::Simplify,
            vec![Point { x: 16., y: 12. }, Point { x: 36., y: 24. }],
            empty
        )
        .unwrap());
    assert!(editor.elements().is_empty());
    assert!(editor.redo());
    assert_eq!(editor.elements().len(), 1);

    // Simplify stroke commit + hydrate after dropping cached patches.
    let sim_res = simplify(
        &base,
        size,
        PixelRect {
            x: 0,
            y: 0,
            width: 64,
            height: 48,
        },
        SimplifyScope::Region,
        SimplifyPalette::Auto,
        2,
        &[OcrWordBox {
            rect,
            text_height: 12,
        }],
        || false,
    )
    .unwrap();
    let sim_spec = InpaintSpec::Simplify {
        scope: SimplifyScope::Region,
        palette: SimplifyPalette::Auto,
        granularity: 2,
        rect: PixelRect {
            x: 0,
            y: 0,
            width: 64,
            height: 48,
        },
        placeholders: sim_res.placeholders,
    };
    editor
        .append_restored_inpaint(
            Tool::Simplify,
            vec![Point { x: 0.0, y: 0.0 }, Point { x: 64.0, y: 48.0 }],
            sim_spec,
        )
        .unwrap();
    assert!(editor.elements()[1]
        .inpaint
        .as_ref()
        .unwrap()
        .patches
        .is_empty());
    assert!(matches!(
        editor.hydrate_inpaint(&base, size, || true),
        Err(InpaintError::Cancelled)
    ));
    assert!(matches!(
        editor.hydrate_inpaint(&base, (32, 96), || false),
        Err(InpaintError::Geometry)
    ));
    assert!(editor.elements()[1]
        .inpaint
        .as_ref()
        .unwrap()
        .patches
        .is_empty());
    editor.hydrate_inpaint(&base, size, || false).unwrap();
    assert!(!editor.elements()[1]
        .inpaint
        .as_ref()
        .unwrap()
        .patches
        .is_empty());
    assert!(editor.layers().unwrap().base.same_storage(&base));
}
