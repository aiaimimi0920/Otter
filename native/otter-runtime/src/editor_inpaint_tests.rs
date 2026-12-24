//! Undo/Redo and patch-hydration tests for non-destructive Magic Eraser & Simplify layers.
use super::*;
use crate::tool_profiles::inpaint::MagicEraserMode;
use otter_core::{
    magic_inpaint::{inpaint_region, InpaintEngine, MaskShape},
    translation_block_layout::PixelRect,
    ui_simplify::{simplify, OcrWordBox, SimplifyPalette, SimplifyScope},
};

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
    editor.hydrate_inpaint(&base, size);
    assert!(!editor.elements()[1]
        .inpaint
        .as_ref()
        .unwrap()
        .patches
        .is_empty());
    assert!(editor.layers().unwrap().base.same_storage(&base));
}
