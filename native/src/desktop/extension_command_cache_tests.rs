//! Real button to remote checkOnly to cache visibility; authorization rejection/source changes leave attachments unchanged, with no image upload/model calls.
use super::*;
use crate::desktop::extension_command_route::{OCR_OVERLAY, TRANSLATION_OVERLAY};
unsafe fn cached() -> Fixture {
    let f = Fixture::new(&catalog());
    let propagation = serde_json::value::RawValue::from_string("{\"revision\":4}".into()).unwrap();
    *f.state().extension_document.borrow_mut() = extension_document::Owner::restore(
        crate::extension_visual::tests::attachments(),
        Some(&propagation),
    );
    crate::desktop::extension_overlay::sync(f.documents[0].window.0, f.state()).unwrap();
    f
}
fn read_check(peer: &mut peer::Peer, command: &str) -> Value {
    let r = peer::read(peer);
    assert_eq!(r["method"], "loom.extension.command.authorize");
    assert_eq!(r["params"]["checkOnly"], true);
    assert_eq!(r["params"]["commandId"], command);
    assert_eq!(r["params"]["target"]["revision"], 4);
    r
}
fn check(peer: &mut peer::Peer, command: &str, allowed: bool) {
    let r = read_check(peer, command);
    peer::send(
        peer,
        peer::response(&r["params"]["requestId"], json!({"authorized":allowed})),
    );
}
fn visibility(f: &Fixture) -> [bool; 2] {
    let c = f.state().canvas.borrow();
    [false, true].map(|translation| {
        c.extension_views
            .as_ref()
            .is_some_and(|views| views.active(&c, None, translation))
    })
}
fn saved_attachments(f: &Fixture) -> Value {
    let mut fields = serde_json::Map::new();
    f.state()
        .extension_document
        .borrow()
        .store
        .write(&mut fields)
        .unwrap();
    fields.remove("extensionState").unwrap()
}
#[test]
fn cached_buttons_only_change_presentation_after_remote_check_and_preserve_source_and_payload() {
    unsafe {
        let mut f = cached();
        let mut saved = saved_attachments(&f);
        assert_eq!(visibility(&f), [true, false]);
        let doc = f.state().canvas.borrow().editor.document_stamp();
        for (translation, command, expected) in [
            (true, TRANSLATION_OVERLAY, [false, true]),
            (false, OCR_OVERLAY, [true, false]),
        ] {
            let (allow, response) = mpsc::channel();
            let (received, wait) = mpsc::channel();
            let (identity, server) = peer::peer(move |p| {
                handshake(p, catalog());
                let request = read_check(p, command);
                received.send(()).unwrap();
                response.recv_timeout(Duration::from_secs(5)).unwrap();
                peer::send(
                    p,
                    peer::response(&request["params"]["requestId"], json!({"authorized":true})),
                );
                assert!(
                    p.read().is_err(),
                    "cache toggle invoked a model or uploaded resources"
                );
            });
            f.begin_button(translation, identity);
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(visibility(&f), [!expected[0], !expected[1]]);
            assert_eq!(saved_attachments(&f), saved);
            allow.send(()).unwrap();
            f.finish();
            server.join().unwrap();
            assert_eq!(visibility(&f), expected);
            saved["revision"] = (saved["revision"].as_u64().unwrap() + 1).into();
            saved["attachments"][1]["overlayVisible"] = translation.into();
            assert_eq!(saved_attachments(&f), saved);
        }
        let owner = f.state().extension_document.borrow();
        assert_eq!(owner.revision(), Some(4));
        assert!(doc.matches(&f.state().canvas.borrow().editor));
    }
}
#[test]
fn remote_denial_and_source_change_while_checking_never_toggle_the_cached_result() {
    unsafe {
        for change in [false, true] {
            let mut f = cached();
            let stamp = f.state().extension_document.borrow().store.stamp();
            assert_eq!(visibility(&f), [true, false]);
            let (ready, wait) = mpsc::channel();
            let (allow, response) = mpsc::channel();
            let (identity, server) = peer::peer(move |p| {
                handshake(p, catalog());
                if change {
                    let request = read_check(p, OCR_OVERLAY);
                    ready.send(()).unwrap();
                    response.recv_timeout(Duration::from_secs(5)).unwrap();
                    peer::send(
                        p,
                        peer::response(&request["params"]["requestId"], json!({"authorized":true})),
                    );
                    ready.send(()).unwrap();
                    assert!(p.read().is_err());
                } else {
                    check(p, OCR_OVERLAY, false);
                }
            });
            f.begin_button(false, identity);
            if change {
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                f.crop_source();
                allow.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            f.finish();
            server.join().unwrap();
            let owner = f.state().extension_document.borrow();
            assert!(stamp.matches(&owner.store), "source changed: {change}");
            assert_eq!(owner.revision(), Some(if change { 5 } else { 4 }));
            assert_eq!(visibility(&f), [!change, false], "source changed: {change}");
        }
    }
}

#[test]
fn ordinary_drawing_preserves_cached_recognition_but_crop_revokes_it() {
    unsafe {
        let f = cached();
        let store = f.state().extension_document.borrow().store.stamp();
        {
            let mut c = f.state().canvas.borrow_mut();
            let source = c.editor.document_stamp();
            c.editor
                .begin(
                    crate::editor::Tool::Brush,
                    crate::viewport::Point { x: 1., y: 1. },
                )
                .unwrap();
            assert!(c.editor.commit());
            assert!(!source.matches_content(&c.editor));
            assert!(source.matches_recognition_source(&c.editor));
        }
        extension_document::observe(f.state());
        assert_eq!(f.state().extension_document.borrow().revision(), Some(4));
        assert_eq!(visibility(&f), [true, false]);
        assert!(store.matches(&f.state().extension_document.borrow().store));

        f.crop_source();
        extension_document::observe(f.state());
        assert_eq!(f.state().extension_document.borrow().revision(), Some(5));
        assert_eq!(visibility(&f), [false, false]);
        assert!(store.matches(&f.state().extension_document.borrow().store));
    }
}
