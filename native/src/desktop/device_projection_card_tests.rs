//! All cases use pure document state and intercepted clipboard writes.
use super::*;
use crate::{
    desktop::{text_pin_builder, Apartment},
    viewport::Point,
};

fn pasted() -> State {
    let prepared =
        text_pin_builder::prepare("中文\npassage".encode_utf16().collect(), || false).unwrap();
    State::from_prepared(prepared).unwrap()
}

#[test]
fn snapshot_card_only_a_fresh_unmodified_paste_can_offer_plaintext() {
    let _apt = Apartment::new().unwrap();
    let state = pasted();
    let consent = Consent {
        frame: Frame::capture(&state.canvas.borrow()).unwrap(),
        private: false,
        text: text(&state, false),
    };
    assert_eq!(consent.text.as_deref(), Some("中文\npassage"));
    assert!(consent.matches(&state));
    assert!(text(&state, true).is_none());
    let mut policy = state.pin_interaction.get();
    policy.force_redaction = true;
    state.pin_interaction.set(policy);
    assert!(text(&state, false).is_none());
    assert!(!consent.matches(&state));
    policy.force_redaction = false;
    state.pin_interaction.set(policy);
    assert!(state
        .canvas
        .borrow_mut()
        .editor
        .redact_rectangles(&[(Point { x: 1.0, y: 1.0 }, Point { x: 16.0, y: 14.0 })])
        .unwrap());
    assert!(text(&state, false).is_none());
    assert!(!consent.matches(&state));
    let mut copy = text_pin_builder::prepare("same".encode_utf16().collect(), || false).unwrap();
    copy.editable.as_mut().unwrap().fresh_text = false;
    assert!(text(&State::from_prepared(copy).unwrap(), false).is_none());
}

#[test]
fn snapshot_card_receipt_never_copies_or_forwards_received_plaintext() {
    let _apt = Apartment::new().unwrap();
    let state = pasted();
    let writes = clipboard::capture_extension_copy(|| {
        remember(&state, &state.canvas.borrow(), Some(Arc::from("received")));
        assert_eq!(text(&state, true).as_deref(), Some("received"));
        assert!(text(&state, false).is_none());
        state.canvas.borrow_mut().image = None;
        assert!(text(&state, true).is_none());
    });
    assert!(writes.is_empty());
}

#[test]
fn snapshot_card_explicit_copy_writes_once_and_private_send_omits_text() {
    use crate::desktop::{document_window::DocumentWindow, workspace_window_fixture as fixture};
    fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let doc = DocumentWindow::create(fixture::register(), pasted(), false).unwrap();
        let (hwnd, state) = (doc.window.0, &*doc.state);
        let writes = clipboard::capture_extension_copy(|| {
            remember(state, &state.canvas.borrow(), Some(Arc::from("remote")));
            execute(hwnd, state, COPY, POINT::default()).unwrap();
            let mut policy = state.pin_interaction.get();
            policy.force_redaction = true;
            state.pin_interaction.set(policy);
            assert!(execute(hwnd, state, COPY, POINT::default()).is_err());
            let consent = authorize(hwnd, state).unwrap();
            assert!(consent.private && consent.text.is_none() && consent.matches(state));
        });
        assert_eq!(writes, vec!["remote\0".encode_utf16().collect::<Vec<_>>()]);
    });
}
