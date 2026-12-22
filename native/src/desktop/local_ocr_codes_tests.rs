//! Unit tests for unified offline OCR + `rxing` QR/barcode decoding (no extra buttons).
use super::*;
use crate::desktop::image::Image;
use otter_core::native_ocr_text::to_attachment_payload;
use std::sync::atomic::AtomicBool;

#[test]
fn unified_offline_pass_emits_qr_text_and_inert_overlay_cards() {
    let payload = "https://example.invalid/pure-qr";
    let (w, h, pixels) = crate::native_barcode::tests::render_qr_pbgra(payload, 6, 24);
    let cancel = AtomicBool::new(false);
    let (mut doc, scene, codes) = run_unified_offline(w, h, &pixels, false, &cancel).unwrap();
    let incomplete = to_attachment_payload(&doc)["incomplete"].clone();
    let combined = combined_payload(&mut doc, &codes);
    assert_eq!(combined["incomplete"], incomplete);
    assert_eq!(combined["fullText"], doc.full_text);
    assert_eq!(combined["codes"][0]["inertUri"], true);
    assert!(codes.iter().any(|c| c.text == payload));
    assert!(doc.full_text.contains(payload));
    let children = scene["children"].as_array().expect("scene children");
    let card = children
        .iter()
        .find(|n| {
            n["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("ocr-code-"))
        })
        .expect("missing inert qr overlay card");
    assert!(card.get("events").is_none());
    assert_eq!(card["children"][0]["props"]["selectable"], true);
    assert!(card["children"][0].get("events").is_none());
    assert!(card["children"][0]["props"]["text"]
        .as_str()
        .unwrap()
        .contains(payload));

    // Confirm silent_ocr_job's default offline runner returns decoded QR text too.
    let img = Image {
        width: w,
        height: h,
        pixels: pixels.into(),
    };
    let text = super::super::silent_ocr_job::default_native_ocr(&img, false, &cancel)
        .unwrap()
        .expect("silent ocr should include QR text");
    assert!(text.contains(payload));
}

#[test]
fn committed_ink_retires_ocr_text_but_preserves_snap_geometry() {
    use crate::{editor::Tool, viewport::Point};
    let state = State::new(
        Some(crate::image_decode::Image {
            width: 64,
            height: 64,
            pixels: [17, 255, 0, 255].repeat(64 * 64).into(),
        }),
        true,
    )
    .unwrap();
    let (_, evidence) = Source::capture_document(&state).unwrap();
    let doc = OcrDocument {
        source_width: 64,
        source_height: 64,
        full_text: "stale".into(),
        lines: vec![otter_core::native_ocr_text::LineBox {
            text: "stale".into(),
            left: 1.,
            top: 2.,
            width: 25.,
            height: 12.,
            words: Vec::new(),
        }],
    };
    *state.local_ocr.borrow_mut() = Some(Cached {
        stamp: state.canvas.borrow().editor.document_stamp(),
        snap: SnapGeometry::from_document(&doc),
        text: Some(TextCache {
            evidence,
            payload: to_attachment_payload(&doc),
            digest: "test-digest".into(),
            scene: Value::Null,
            visible: true,
            generation: 1,
        }),
    });
    assert!(cached_payload(&state).is_some());
    assert_eq!(overlay_token(&state), Some(1));
    {
        let mut c = state.canvas.borrow_mut();
        c.editor
            .begin(Tool::Rectangle, Point { x: 2., y: 2. })
            .unwrap();
        c.editor.extend(Point { x: 25., y: 25. }).unwrap();
        assert!(c.editor.commit());
    }
    assert!(cached_payload(&state).is_none() && overlay_token(&state).is_none());
    assert!(cached_snap_geometry(&state, &state.canvas.borrow().editor).is_some());
}
