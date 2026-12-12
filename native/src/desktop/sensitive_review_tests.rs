//! No user clipboard, OCR provider, external process or network.
use super::*;
use crate::desktop::image::Image;
use std::sync::atomic::AtomicBool;

fn image() -> Image {
    Image {
        width: 64,
        height: 64,
        pixels: [17, 255, 0, 255].repeat(64 * 64).into(),
    }
}

fn fixture() -> State {
    let state = State::new(Some(image()), true).unwrap();
    let mut ocr = crate::unit_attachment_store::tests::attachment();
    ocr["payload"] = serde_json::json!({
        "sourceWidth":64,"sourceHeight":64,
        "fullText":"dev@example.test\nnormal\n13800000000",
        "textBlocks":[
            {"left":4,"top":4,"width":53,"height":10,"text":"dev@example.test"},
            {"left":4,"top":24,"width":53,"height":10,"text":"normal"},
            {"left":4,"top":44,"width":53,"height":10,"text":"13800000000"}
        ],
    });
    let digest = crate::unit_attachment_json::digest(&ocr["payload"]);
    ocr["payloadDigest"] = serde_json::json!(digest);
    state.extension_document.borrow_mut().store =
        crate::unit_attachment_store::tests::store(vec![ocr]);
    extension_document::observe(&state);
    {
        let mut document = state.extension_document.borrow_mut();
        let revision = document.revision().unwrap();
        document.egress_ocr = Proof::capture(&state, &document, revision);
    }
    state
}

#[test]
fn sensitive_review_cancel_preserves_image_and_replacement_invalidates_scan() {
    let state = fixture();
    let stamp = state.canvas.borrow().editor.document_stamp();
    assert!(eligible(&state));
    assert_eq!(candidates(&state).unwrap().len(), 2);
    assert!(!commit(&state, &[]).unwrap());
    assert!(stamp.matches(&state.canvas.borrow().editor));
    assert!(Proof::text(&state).is_some());
    state.canvas.borrow_mut().image = Some(image());
    assert!(candidates(&state).is_none());
    assert!(state.canvas.borrow().editor.elements().is_empty());
}

#[test]
fn sensitive_review_masks_only_approved_pixels_and_invalidates_original_ocr() {
    let state = fixture();
    let selected = candidates(&state).unwrap();
    assert_eq!(selected.len(), 2);
    assert!(commit(&state, &[selected[0].area]).unwrap());
    assert!(candidates(&state).is_none());
    assert!(Proof::text(&state).is_none());
    let (source, _) = Source::capture_display(&state).unwrap();
    let composed = source.compose(&AtomicBool::new(false)).unwrap();
    for (row, expected) in [
        (7, [0, 0, 0, 255]),
        (28, [17, 255, 0, 255]),
        (47, [17, 255, 0, 255]),
    ] {
        let i = (64 * row + 12) * 4;
        assert_eq!(&composed.pixels[i..i + 4], &expected, "row={row}");
    }
    assert!(state.canvas.borrow_mut().editor.undo());
    assert!(state.canvas.borrow().editor.elements().is_empty());
    assert!(!state.canvas.borrow_mut().editor.undo());
}
