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
fn empty_mask_scan_leaves_private_pin_ready_for_output_and_manual_edits() {
    use crate::desktop::{
        document_window::DocumentWindow, workspace_window_fixture as windows_fixture,
    };
    windows_fixture::with_private_input_desktop(|| unsafe {
        let doc = DocumentWindow::create(windows_fixture::register(), fixture(), false).unwrap();
        let (h, s) = (doc.window.0, &*doc.state);
        let mut policy = s.pin_interaction.get();
        policy.force_redaction = true;
        s.pin_interaction.set(policy);
        let before = display_snapshot::Stamp::capture(&s.canvas.borrow(), None);
        finish(h, s, Vec::new()).unwrap();
        assert!(before.matches(&s.canvas.borrow(), None));
        assert!(output_ready(h, s));
        assert!(commit(s, &[(Point { x: 2., y: 2. }, Point { x: 16., y: 12. })]).unwrap());
        assert!(!before.matches(&s.canvas.borrow(), None));
        s.pin_locked.set(true);
        assert!(!output_ready(h, s));
    });
}

#[test]
fn local_mask_keeps_ink_and_undo_removes_both_masks_only() {
    let s = fixture();
    {
        let mut c = s.canvas.borrow_mut();
        c.editor
            .begin(crate::editor::Tool::Rectangle, Point { x: 2., y: 2. })
            .unwrap();
        c.editor.extend(Point { x: 20., y: 20. }).unwrap();
        assert!(c.editor.commit());
    }
    extension_document::observe(&s);
    assert!(Proof::text(&s).is_none());
    let rects = areas(
        &s,
        Proof::local_payload(&s, &s.extension_document.borrow()).unwrap(),
    )
    .unwrap();
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0].0, Point { x: 2., y: 2. });
    assert!(commit(&s, &rects).unwrap());
    extension_document::observe(&s);
    assert!(Proof::local_payload(&s, &s.extension_document.borrow()).is_none());
    let mut c = s.canvas.borrow_mut();
    assert_eq!(c.editor.elements().len(), 3);
    assert!(c.editor.undo());
    assert_eq!(c.editor.elements().len(), 1);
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

#[test]
fn auto_match_fill_samples_exterior_and_mosaic_commits_opaque_cells() {
    use otter_core::wave2_prefs::{AutoRedactStyle, InteractionExtras};
    let state = fixture();
    // Auto-match fill picks the green exterior RGB (R=0, G=255, B=17) and commits as solid_mask.
    state.interaction_extras.set(InteractionExtras {
        redact_style: AutoRedactStyle::AutoMatchFill,
        ..Default::default()
    });
    let selected = candidates(&state).unwrap();
    assert!(commit(&state, &[selected[0].area]).unwrap());
    assert_eq!(
        state.canvas.borrow().editor.elements()[0].solid_mask,
        Some(crate::stroke_style::Color(0, 255, 17))
    );
    assert!(state.canvas.borrow_mut().editor.undo());

    // Coarse mosaic commits effect_rect with solid_mask=None and mosaic_cell=12.0.
    state.interaction_extras.set(InteractionExtras {
        redact_style: AutoRedactStyle::Mosaic,
        ..Default::default()
    });
    assert!(commit(&state, &[selected[0].area]).unwrap());
    let canvas = state.canvas.borrow();
    let el = &canvas.editor.elements()[0];
    assert!(el.effect_rect && el.solid_mask.is_none() && el.mosaic_cell == 12.0);
}
