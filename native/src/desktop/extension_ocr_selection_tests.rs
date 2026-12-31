//! Exercise the selected-text request across the real session protocol with a local peer.
use super::*;
#[test]
fn ocr_selection_translation_offline_guides_to_settings_without_sending_or_queueing() {
    use crate::desktop::{silent_capture_toast as toast, workspace_window_fixture};
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let f = Fixture::new(&catalog());
        let hwnd = f.documents[0].window.0;
        for (connected, text, message, settings) in [
            (false, "选段".into(), "toast-ocr-translate-connect", true),
            (
                true,
                "a".repeat(16385),
                "toast-ocr-translate-selection",
                false,
            ),
        ] {
            f.state().authorization.borrow_mut().connected = connected;
            selection::request(hwnd, f.state(), text).unwrap();
            assert_eq!(toast::test_title(), crate::ui_text::text(message));
            let (_, action) = toast::hide_and_clear(false);
            assert_eq!(matches!(action, toast::Action::LoomSettings), settings);
            assert!(!busy(f.state()) && requested_command(f.state()).is_none());
            assert!(f.documents[0].is_alive());
        }
        assert!(selection::available(f.state(), &"字".repeat(16384)));
        toast::shutdown();
    });
}
#[test]
fn ocr_selection_authorizes_only_selected_text_without_installing_attachment() {
    use crate::desktop::{silent_capture_toast as toast, workspace_window_fixture};
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let data = catalog();
        let mut f = Fixture::new(&data);
        assert!(!selection::available(f.state(), "选段"));
        f.state().authorization.borrow_mut().connected = true;
        assert!(selection::available(f.state(), "选段"));
        let (identity, server) = peer::peer(move |p| {
            handshake(p, data);
            authorize(p, TRANSLATE, true);
            authorize(p, TRANSLATE, false);
            let r = peer::read(p);
            let call = &r["params"]["invocation"];
            assert_eq!(call["commandId"], TRANSLATE);
            let input = &call["input"];
            assert_eq!(input["text"], "选段");
            assert!(input.get("sourceAttachment").is_none());
            assert!(
                r["params"].get("resourceUploads").is_none()
                    && call.get("unitAttachments").is_none()
            );
            let id = &call["requestId"];
            peer::send(
                p,
                peer::response(
                    id,
                    json!({"protocol":"loom.extension.v1","apiVersion":"1.0","requestId":id,
                "status":"succeeded","effects":[{"type":"attachment.upsert","payload":{
                    "attachmentId":"neuro.official/text-translation.result","typeId":crate::extension_visual::TRANSLATION,
                    "schemaVersion":"1","revision":1,"priorRevision":0,"resourceRefs":[],
                    "payload":{"sourceRevision":0,"originalText":"选段","text":"Sample"}}}]}),
                ),
            );
        });
        selection::request(f.documents[0].window.0, f.state(), "选段".into()).unwrap();
        assert!(busy(f.state()));
        assert_eq!(
            toast::test_title(),
            crate::ui_text::text("toast-ocr-translating")
        );
        selection::request(f.documents[0].window.0, f.state(), "其他文字".into()).unwrap();
        assert_eq!(
            toast::test_title(),
            crate::ui_text::text("toast-ocr-translate-busy")
        );
        assert_eq!(requested_command(f.state()).as_deref(), Some(TRANSLATE));
        f.owner.process_with(&f.documents, &Default::default(), || {
            Source::Fixed(identity)
        });
        f.finish();
        server.join().unwrap();
        assert!(f
            .state()
            .extension_document
            .borrow()
            .store
            .items()
            .is_empty());
        assert_eq!(
            toast::test_title(),
            crate::ui_text::text("toast-ocr-translation")
        );
        toast::shutdown();
    });
}
