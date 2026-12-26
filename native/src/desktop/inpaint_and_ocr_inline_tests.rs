//! Phase 1 (W3-4) host integration tests:
//! - Edit strip dropdown placement (`ERASER -> MAGIC_ERASER`, `EFFECT -> SIMPLIFY`) and SVG validity
//! - Magic Eraser & 4-stage Simplify Undo/Redo, sidecar round-trip, and irreversible PNG flatten
//! - Standalone offline OCR inline edit (`Blocks::read_local_ocr` -> `Layer::prepare_local_ocr`,
//!   `Inpaint`/`FrostedOverlay` modes, `toolbar_peek`, reset, and irreversible flattened PNG bake)
use super::{
    export::style::Snapshot,
    image::Image,
    tool_commands,
    tool_panel::strip::catalog,
    translation_blocks::Blocks,
    translation_export_bake::{Data, Map},
    translation_layer::Layer,
    translation_overrides::{Mode, Table},
    State,
};
use crate::{
    capture_history::vectors,
    editor::{inpaint::InpaintLayer, Tool},
    tool_profiles::inpaint::MagicEraserMode,
    viewport::Point,
};
use otter_core::{
    magic_inpaint::{inpaint_region, InpaintEngine, MaskShape},
    pixels::Pixels,
    translation_block_layout::PixelRect,
    ui_simplify::{simplify, OcrWordBox, SimplifyPalette, SimplifyScope},
};
use serde_json::json;
use std::sync::{atomic::AtomicBool, Arc};

fn decode_png_rgba(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let img = super::export::decode_png(png.to_vec());
    (img.width, img.height, img.pixels.to_vec())
}

#[test]
fn inpaint_and_ocr_inline_edit_strip_placement_and_icons_are_valid() {
    let items = catalog::items();
    let buttons: Vec<_> = items
        .iter()
        .filter_map(|it| match it {
            neuro_mini_ui::Item::Button(b) => Some(b),
            _ => None,
        })
        .collect();
    // Exact 15 existing primary toolbar buttons preserved (zero button bloat).
    assert_eq!(buttons.len(), 15);

    let eraser = buttons.iter().find(|b| b.id == 0x57).unwrap();
    assert!(eraser.dropdown);
    assert_eq!(catalog::choices(0x57), &[0x57, tool_commands::MAGIC_ERASER]);

    let effect = catalog::choices(catalog::EFFECT);
    assert!(effect.contains(&tool_commands::SIMPLIFY));
    assert_eq!(effect.last().copied(), Some(tool_commands::SIMPLIFY));

    // Distinct non-colliding command IDs (avoid copy_job::COMMAND_BEAUTIFIED = 0x21f9).
    assert_ne!(tool_commands::SIMPLIFY, super::copy_job::COMMAND_BEAUTIFIED);
    assert_ne!(tool_commands::MAGIC_ERASER, tool_commands::SIMPLIFY);

    for cmd in [tool_commands::MAGIC_ERASER, tool_commands::SIMPLIFY] {
        super::tool_panel::strip::icons::icon(cmd)
            .validate()
            .unwrap();
    }
}

#[test]
fn inpaint_and_ocr_inline_magic_eraser_simplify_round_trip_and_bake() {
    let _apt = super::Apartment::new().unwrap();
    let size = (96u32, 64u32);
    let mut raw = vec![235u8; 96 * 64 * 4];
    // Paint a bright red sensitive box inside a uniform light-gray panel.
    for y in 20..40 {
        for x in 24..64 {
            let i = (y * 96 + x) * 4;
            raw[i..i + 4].copy_from_slice(&[10, 10, 240, 255]);
        }
    }
    let base = Pixels::from(raw);
    let img = Image {
        width: size.0,
        height: size.1,
        pixels: base.clone(),
    };
    let mut state = State::new(Some(img.clone()), true).unwrap();
    let target = PixelRect {
        x: 24,
        y: 20,
        width: 40,
        height: 20,
    };
    let patch = inpaint_region(
        &base,
        size,
        &MaskShape::Rect(target),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    {
        let mut c = state.canvas.borrow_mut();
        c.editor
            .commit_inpaint(
                Tool::MagicEraser,
                vec![Point { x: 24.0, y: 20.0 }, Point { x: 64.0, y: 40.0 }],
                InpaintLayer::from_magic(
                    MagicEraserMode::Rect,
                    InpaintEngine::Auto,
                    24.0,
                    Some(target),
                    Vec::new(),
                    patch,
                ),
            )
            .unwrap();
        let sim = simplify(
            &base,
            size,
            PixelRect {
                x: 0,
                y: 0,
                width: 96,
                height: 64,
            },
            SimplifyScope::Region,
            SimplifyPalette::Auto,
            2,
            &[OcrWordBox {
                rect: target,
                text_height: 16,
            }],
            || false,
        )
        .unwrap();
        c.editor
            .commit_inpaint(
                Tool::Simplify,
                vec![Point { x: 0.0, y: 0.0 }, Point { x: 96.0, y: 64.0 }],
                InpaintLayer::from_simplify(
                    SimplifyScope::Region,
                    SimplifyPalette::Auto,
                    2,
                    PixelRect {
                        x: 0,
                        y: 0,
                        width: 96,
                        height: 64,
                    },
                    sim.placeholders,
                    sim.patches,
                ),
            )
            .unwrap();
    }

    // Undo / Redo preserves base storage & toggles stroke count cleanly.
    {
        let mut c = state.canvas.borrow_mut();
        assert_eq!(c.editor.elements().len(), 2);
        assert!(c.editor.undo());
        assert_eq!(c.editor.elements().len(), 1);
        assert!(c.editor.redo());
        assert_eq!(c.editor.elements().len(), 2);
    }

    // Sidecar encode/restore round-trip hydrates both layers cleanly.
    let cancel = AtomicBool::new(false);
    let encoded = vectors::encode_editor(&state.canvas.borrow().editor, None, &cancel)
        .unwrap()
        .expect("non-empty sidecar");
    let restored = vectors::restore_editor(&encoded, &img, &cancel).unwrap();
    assert_eq!(restored.elements().len(), 2);
    assert_eq!(restored.elements()[0].tool, Tool::MagicEraser);
    assert_eq!(restored.elements()[1].tool, Tool::Simplify);
    assert!(!restored.elements()[0]
        .inpaint
        .as_ref()
        .unwrap()
        .patches
        .is_empty());
    assert!(!restored.elements()[1]
        .inpaint
        .as_ref()
        .unwrap()
        .patches
        .is_empty());

    // Irreversible flattened PNG export overwrites the original sensitive red pixels.
    let png = Snapshot::default()
        .encoded_png(&img, &restored, 1.0)
        .unwrap();
    let (_, _, flat) = decode_png_rgba(&png);
    let center = (30 * 96 + 44) * 4;
    // Original was pure red (R=240, G=10, B=10); flattened must no longer leak it.
    assert!(
        flat[center + 2] < 220 || flat[center] > 40,
        "original sensitive red pixel leaked: {:?}",
        &flat[center..center + 4]
    );
    let _ = &mut state;
}

#[test]
fn adjacent_translation_backdrops_do_not_restore_neighboring_ink() {
    let _apt = super::Apartment::new().unwrap();
    let mut raw = vec![255; 120 * 70 * 4];
    for y in 8..12 {
        for (x, color) in [(39, [0, 0, 255, 255]), (50, [0, 0, 0, 255])] {
            raw[(y * 120 + x) * 4..][..4].copy_from_slice(&color);
        }
    }
    let img = Image {
        width: 120,
        height: 70,
        pixels: Pixels::from(raw),
    };
    let payload = json!({"sourceWidth":120,"sourceHeight":70,"textBlocks":[
        {"left":20,"top":0,"width":20,"height":20,"text":"a"},
        {"left":41,"top":0,"width":20,"height":20,"text":"b"}
    ]});
    let region = crate::crop_geometry::Rect {
        x: 0.,
        y: 0.,
        width: 120.,
        height: 70.,
    };
    let mut blocks = Blocks::read_local_ocr(&payload, "test", 1, (120, 70), region).unwrap();
    blocks.ocr_only = false;
    for _ in 0..2 {
        let data = Data::prepare(&img, &blocks, Map::new(None), None).unwrap();
        for x in [39, 50] {
            let i = (9 * 120 + x) * 4;
            assert_ne!(&data.base.pixels[i..i + 4], &img.pixels[i..i + 4], "x={x}");
        }
        blocks.items.reverse();
    }
}

#[test]
fn ocr_append_respects_fractional_neighbor_edges() {
    let _apt = super::Apartment::new().unwrap();
    let img = Image {
        width: 120,
        height: 48,
        pixels: Pixels::from(vec![255; 120 * 48 * 4]),
    };
    let region = crate::crop_geometry::Rect {
        x: 0.,
        y: 0.,
        width: 120.,
        height: 48.,
    };
    for (x, y, spare) in [(50.5, 8, 0), (54., 8, 3), (50.5, 20, 69)] {
        let payload = json!({"sourceWidth":120,"sourceHeight":48,"textBlocks":[
            {"left":10,"top":8,"width":40.5,"height":12,"text":"A"},
            {"left":x,"top":y,"width":20,"height":12,"text":"B"}
        ]});
        let blocks = Blocks::read_local_ocr(&payload, "test", 1, (120, 48), region).unwrap();
        let data = Data::prepare(&img, &blocks, Map::new(None), None).unwrap();
        assert_eq!(data.blocks[0].glyphs.spare_width(), spare, "x={x},y={y}");
    }
}

#[test]
fn inpaint_and_ocr_inline_standalone_ocr_edit_modes_peek_reset_and_bake() {
    let _apt = super::Apartment::new().unwrap();
    let size = (120u32, 48u32);
    let mut raw = vec![248u8; 120 * 48 * 4];
    // Dark text stroke inside OCR block so inpaint actually alters pixels.
    for y in 16..28 {
        for x in 20..88 {
            if x % 6 < 2 {
                let i = (y * 120 + x) * 4;
                raw[i..i + 4].copy_from_slice(&[20, 20, 20, 255]);
            }
        }
    }
    let img = Image {
        width: size.0,
        height: size.1,
        pixels: Pixels::from(raw.clone()),
    };
    let payload = json!({
        "sourceWidth": 120.0,
        "sourceHeight": 48.0,
        "textBlocks": [
            { "left": 18.0, "top": 12.0, "width": 74.0, "height": 22.0, "text": "SECRET" }
        ]
    });
    let digest = super::local_ocr_inline::payload_digest(&payload).unwrap();
    let region = crate::crop_geometry::Rect {
        x: 0.0,
        y: 0.0,
        width: 120.0,
        height: 48.0,
    };
    let blocks = Arc::new(Blocks::read_local_ocr(&payload, &digest, 1, size, region).unwrap());
    assert!(blocks.ocr_only);
    assert_eq!(blocks.items[0].source, "SECRET");

    let state = State::new(Some(img.clone()), true).unwrap();
    let map = Map::new(None);
    let unedited_data = Data::prepare(&img, &blocks, map, None).unwrap();
    assert!(unedited_data.base.pixels.same_storage(&img.pixels));
    let src1 = super::extension_document::Source::capture(&state.canvas.borrow(), None);
    state.canvas.borrow_mut().translation = Some(Layer::new(
        src1,
        blocks.clone(),
        unedited_data,
        Mode::Inpaint,
    ));
    // Unedited standalone OCR layer must NOT alter display or export.
    assert!(super::translation_layer::visible(&state.canvas.borrow(), None).is_none());

    // Edit the OCR block text and verify Inpaint mode activates display & export bake.
    let mut table = Table::default();
    assert!(table.change(&blocks.key, 0, Some("REDACTED".into())));
    assert!(table.bind_local(&blocks, [120, 48]));
    let mut fields = serde_json::Map::new();
    super::translation_overrides::TranslationOverrides::write(
        table.snapshot(None).as_deref(),
        &mut fields,
    )
    .unwrap();
    let raw_edits = serde_json::value::to_raw_value(&fields["translationUserEdits"]).unwrap();
    assert!(Table::restore(Some(&raw_edits), None, Some(2))
        .local_key()
        .is_none());
    let saved = Table::restore(Some(&raw_edits), None, Some(1));
    assert_eq!(saved.load(&blocks.key).unwrap().edit(0), Some("REDACTED"));
    assert!(saved.local_blocks([119, 48]).is_none());
    assert!(
        super::local_ocr_inline::saved_layer(&state.canvas.borrow(), &saved)
            .unwrap()
            .unwrap()
            .has_edits()
    );
    assert!(state.extension_document.borrow_mut().local_history.record(
        &mut state.canvas.borrow_mut().editor,
        Table::default(),
        saved
    ));
    for redo in [false, true] {
        let id = {
            let mut c = state.canvas.borrow_mut();
            assert!(if redo {
                c.editor.redo()
            } else {
                c.editor.undo()
            });
            let Some(crate::editor::PinValue::LocalText(id)) = c.editor.take_pin_change() else {
                panic!("missing text history")
            };
            id
        };
        super::local_ocr_inline::restore_edit(&state, id).unwrap();
        assert_eq!(
            super::translation_layer::visible(&state.canvas.borrow(), None).is_some(),
            redo
        );
    }
    let edited_data = Data::prepare(&img, &blocks, map, table.load(&blocks.key)).unwrap();
    assert!(!edited_data.base.pixels.same_storage(&img.pixels));
    assert_eq!(&img.pixels[..], &raw[..]);
    {
        let src2 = super::extension_document::Source::capture(&state.canvas.borrow(), None);
        let mut c = state.canvas.borrow_mut();
        c.translation = Some(Layer::new(src2, blocks.clone(), edited_data, Mode::Inpaint));
    }
    assert!(super::translation_layer::visible(&state.canvas.borrow(), None).is_some());

    // Peek Original hides the edited overlay temporarily.
    state
        .canvas
        .borrow_mut()
        .translation
        .as_mut()
        .unwrap()
        .toolbar_peek = true;
    assert!(super::translation_layer::visible(&state.canvas.borrow(), None).is_none());
    state
        .canvas
        .borrow_mut()
        .translation
        .as_mut()
        .unwrap()
        .toolbar_peek = false;

    // Export PNG irreversibly bakes the edited text & removes the dark "SECRET" stripes.
    let snap = Snapshot::capture_output(&state.canvas.borrow(), None);
    let png = snap
        .encoded_png(&img, &state.canvas.borrow().editor, 1.0)
        .unwrap();
    let (_, _, flat) = decode_png_rgba(&png);
    let mut orig_dark_count = 0usize;
    let mut flat_dark_count = 0usize;
    for y in 16..28 {
        for x in 20..88 {
            let i = (y * 120 + x) * 4;
            if raw[i] < 40 {
                orig_dark_count += 1;
            }
            if flat[i] < 40 {
                flat_dark_count += 1;
            }
        }
    }
    assert!(orig_dark_count > 100);
    assert!(
        flat_dark_count < orig_dark_count,
        "baked PNG should replace original dark strokes ({flat_dark_count} vs {orig_dark_count})"
    );

    // Toggle to FrostedOverlay mode and verify it prepares cleanly.
    table.toggle_mode(&blocks.key);
    assert_eq!(
        table.load(&blocks.key).unwrap().mode(),
        Mode::FrostedOverlay
    );
    let frosted_data = Data::prepare(&img, &blocks, map, table.load(&blocks.key)).unwrap();
    assert_eq!(frosted_data.blocks[0].text, "REDACTED");

    // Reset override returns block to unedited transparent state.
    assert!(table.change(&blocks.key, 0, None));
    let reset_data = Data::prepare(&img, &blocks, map, table.load(&blocks.key)).unwrap();
    assert!(reset_data.base.pixels.same_storage(&img.pixels));
    let src3 = super::extension_document::Source::capture(&state.canvas.borrow(), None);
    state.canvas.borrow_mut().translation =
        Some(Layer::new(src3, blocks, reset_data, Mode::FrostedOverlay));
    assert!(super::translation_layer::visible(&state.canvas.borrow(), None).is_none());

    // A saved edit is a user layer, not a reusable proof. Changing an unrelated
    // pixel invalidates recognition without losing the edit or its undo pair.
    super::extension_document::observe(&state);
    let before = state.extension_document.borrow().revision().unwrap();
    let target = PixelRect {
        x: 98,
        y: 4,
        width: 12,
        height: 10,
    };
    let patch = inpaint_region(
        &img.pixels,
        size,
        &MaskShape::Rect(target),
        InpaintEngine::Auto,
        || false,
    )
    .unwrap();
    assert!(state
        .canvas
        .borrow_mut()
        .editor
        .commit_inpaint(
            Tool::MagicEraser,
            vec![Point { x: 98., y: 4. }, Point { x: 110., y: 14. }],
            InpaintLayer::from_magic(
                MagicEraserMode::Rect,
                InpaintEngine::Auto,
                8.,
                Some(target),
                Vec::new(),
                patch
            )
        )
        .unwrap());
    super::extension_document::observe(&state);
    let owner = state.extension_document.borrow();
    assert_eq!(owner.revision(), Some(before + 1));
    assert_eq!(
        owner.translations.local_key().unwrap().source_revision,
        before + 1
    );
    let fields = owner
        .translations
        .history_edits()
        .unwrap()
        .history_fields()
        .unwrap();
    let bytes = vectors::encode_editor(
        &state.canvas.borrow().editor,
        Some(&fields),
        &AtomicBool::new(false),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        vectors::restore_editor(&bytes, &img, &AtomicBool::new(false))
            .unwrap()
            .elements()
            .len(),
        1
    );
    let restored = Table::from_history(&bytes, [120, 48]).unwrap().unwrap();
    assert_eq!(
        restored
            .load(restored.local_key().unwrap())
            .unwrap()
            .edit(0),
        Some("REDACTED")
    );
}
