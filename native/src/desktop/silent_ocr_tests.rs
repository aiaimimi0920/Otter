//! Silent OCR end-to-end tests: mock Loom peer, multi-band dense recognition, CRLF clipboard write, error classification, `[Pin image]` fallback, and pixel lease release.
use super::super::{
    capability_job::Source,
    clipboard::capture_extension_copy,
    document_window::DocumentWindow,
    extension_command_route::OCR,
    image::Image,
    silent_capture_toast::{self, Tone},
    State,
};
use super::{
    poll_with_sequence, shutdown, start_with_runner, start_with_sequence, test_wait_finished,
};
use crate::loom_extension_session::test_peer as peer;
use crate::loom_extension_snapshot::Snapshot;
use otter_media::native_ocr::NativeOcrError;
use serde_json::{json, Value};
use std::sync::Arc;
use windows::Win32::Foundation::POINT;

const LEASE: &str = "extension-auth:01234567-89ab-4cde-8123-0123456789ab";

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        unsafe {
            shutdown();
            crate::desktop::quick_access_dock::shutdown();
            silent_capture_toast::shutdown();
        }
    }
}

fn ocr_catalog() -> Value {
    let mut v = crate::extension_visual::tests::catalog_value();
    let perms = json!([
        "hook.unit.image.read",
        "hook.unit.attachments.read",
        "hook.unit.attachments.write",
        "hook.notice.show"
    ]);
    v["plugins"][0]["effectivePermissions"] = perms.clone();
    v["contributions"]["commands"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": OCR,
            "commandId": OCR,
            "pluginId": crate::extension_visual::OCR,
            "scopeId": "scope:ocr",
            "when": "unit.kind == 'sticker' && unit.hasImage",
            "payload": { "permissions": perms }
        }));
    v
}

fn ocr_attachment(full_text: &str) -> Value {
    let mut value = crate::unit_attachment_store::tests::attachment();
    value["priorRevision"] = 0.into();
    value["payload"] = json!({
        "fullText": full_text, "sourceWidth": 4, "sourceHeight": 2, "textBlocks": [], "visible": true
    });
    value
}

fn serve_ocr_bands(
    data: Value,
    replies: Vec<Result<&'static str, (&'static str, &'static str)>>,
    expect_quick: bool,
) -> (
    crate::loom_bridge_identity::Identity,
    std::thread::JoinHandle<()>,
) {
    peer::peer(move |p| {
        let mut h = peer::handshake_data();
        h["snapshot"] = data;
        peer::handshake(p, h);
        for reply in replies {
            let auth = peer::read(p);
            assert_eq!(auth["method"], "loom.extension.command.authorize");
            peer::send(
                p,
                peer::response(
                    &auth["params"]["requestId"],
                    json!({ "authorizationId": LEASE }),
                ),
            );
            let inv = peer::read(p);
            assert_eq!(inv["method"], "loom.extension.command.invoke");
            if expect_quick {
                assert_eq!(inv["params"]["invocation"]["input"]["mode"], "quick");
            }
            use base64::Engine;
            let b64 = inv["params"]["resourceUploads"][0]["dataBase64"]
                .as_str()
                .unwrap();
            let png = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            let id = &inv["params"]["invocation"]["requestId"];
            let result = match reply {
                Ok(text) => json!({
                    "protocol": "loom.extension.v1", "apiVersion": "1.0", "requestId": id,
                    "status": "succeeded",
                    "effects": [{ "type": "attachment.upsert", "payload": ocr_attachment(text) }]
                }),
                Err((code, msg)) => json!({
                    "protocol": "loom.extension.v1", "apiVersion": "1.0", "requestId": id,
                    "status": "failed", "effects": [], "error": { "code": code, "message": msg }
                }),
            };
            peer::send(p, peer::response(id, result));
        }
    })
}

fn sample_image() -> Image {
    Image {
        width: 4,
        height: 2,
        pixels: vec![200; 4 * 2 * 4].into(),
    }
}

fn dense_page_image() -> (Image, usize) {
    let (w, h) = (1200u32, 320u32);
    let mut raw = vec![248u8; (w * h * 4) as usize];
    for px in raw.chunks_exact_mut(4) {
        px[3] = 255;
    }
    for y in (8..h - 8).filter(|y| y % 20 < 12) {
        for x in (16..w - 16).step_by(3) {
            let off = ((y * w + x) * 4) as usize;
            raw[off..off + 4].copy_from_slice(&[18, 22, 30, 255]);
        }
    }
    let bands = otter_core::silent_ocr_tiling::Plan::build(w, h, &raw)
        .unwrap()
        .bands()
        .len();
    assert!(bands >= 2);
    (
        Image {
            width: w,
            height: h,
            pixels: raw.into(),
        },
        bands,
    )
}

unsafe fn run_peer(
    doc: &DocumentWindow,
    image: Image,
    origin: POINT,
    data: Value,
    replies: Vec<Result<&'static str, (&'static str, &'static str)>>,
    quick: bool,
) -> Vec<Vec<u16>> {
    let (id, server) = serve_ocr_bands(data, replies, quick);
    let out = capture_extension_copy(|| {
        start_with_sequence(doc.window.0, &doc.state, image, origin, 41, || {
            Some(Source::Fixed(id))
        });
        test_wait_finished();
        poll_with_sequence(doc.window.0, || 41);
    });
    server.join().unwrap();
    out
}

#[test]
fn silent_ocr_peer_writes_crlf_clipboard_and_stitches_dense_multi_band_pages() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = super::super::Apartment::new().unwrap();
        let _cleanup = Cleanup;
        let instance = crate::desktop::workspace_window_fixture::register();
        let data = ocr_catalog();
        let state = State::new(None, false).unwrap();
        state.extensions.borrow_mut().snapshot = Some(Arc::new(
            Snapshot::parse(&serde_json::to_vec(&data).unwrap()).unwrap(),
        ));
        let doc = DocumentWindow::create(instance, state, false).unwrap();
        let origin = POINT { x: 40, y: 80 };

        let copied = run_peer(
            &doc,
            sample_image(),
            origin,
            data.clone(),
            vec![Ok("ERR_UPSTREAM_502\ntrace=0x7f4a")],
            false,
        );
        let expected: Vec<u16> = "ERR_UPSTREAM_502\r\ntrace=0x7f4a\0"
            .encode_utf16()
            .collect();
        assert_eq!(copied, vec![expected]);
        assert!(doc.state.new_pin.borrow().is_none());
        assert_eq!(silent_capture_toast::test_snapshot().1, Tone::Success);

        let (dense, count) = dense_page_image();
        let dense_copied = run_peer(
            &doc,
            dense,
            origin,
            data,
            vec![Ok("BAND_LINE"); count],
            true,
        );
        let joined: Vec<u16> = (vec!["BAND_LINE"; count].join("\r\n") + "\0")
            .encode_utf16()
            .collect();
        assert_eq!(dense_copied, vec![joined]);
        assert_eq!(silent_capture_toast::test_snapshot().1, Tone::Success);
    });
}

#[test]
fn silent_ocr_separates_offline_empty_and_runtime_failure_while_preserving_clipboard_and_fallback()
{
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = super::super::Apartment::new().unwrap();
        let _cleanup = Cleanup;
        let instance = crate::desktop::workspace_window_fixture::register();
        let doc =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let origin = POINT { x: -64, y: -96 };

        let offline_copied = capture_extension_copy(|| {
            start_with_runner(
                doc.window.0,
                &doc.state,
                sample_image(),
                origin,
                None,
                11,
                || panic!("offline fallback must not open a Loom connection"),
                |_, _, _| Ok(Some("NATIVE_OCR_OK".into())),
            );
            test_wait_finished();
            poll_with_sequence(doc.window.0, || 11);
        });
        assert_eq!(
            offline_copied,
            vec!["NATIVE_OCR_OK\0".encode_utf16().collect::<Vec<u16>>()]
        );
        assert_eq!(silent_capture_toast::test_snapshot().1, Tone::Success);

        assert!(capture_extension_copy(|| {
            start_with_runner(
                doc.window.0,
                &doc.state,
                sample_image(),
                origin,
                None,
                12,
                || panic!("missing pack must not open a Loom connection"),
                |_, _, _| Err(NativeOcrError::NoLanguagePack),
            );
            test_wait_finished();
            poll_with_sequence(doc.window.0, || 12);
        })
        .is_empty());
        assert_eq!(
            silent_capture_toast::test_title(),
            crate::ui_text::text("toast-ocr-no-lang-pack")
        );

        let empty = crate::extension_visual::tests::catalog_value();
        doc.state.extensions.borrow_mut().snapshot = Some(Arc::new(
            Snapshot::parse(&serde_json::to_vec(&empty).unwrap()).unwrap(),
        ));
        assert!(capture_extension_copy(|| {
            start_with_runner(
                doc.window.0,
                &doc.state,
                sample_image(),
                origin,
                None,
                13,
                || panic!("missing Loom OCR command must use native OCR without connecting"),
                |_, _, _| Ok(None),
            );
            test_wait_finished();
            poll_with_sequence(doc.window.0, || 13);
        })
        .is_empty());
        assert_eq!(
            silent_capture_toast::test_title(),
            crate::ui_text::text("toast-ocr-empty")
        );

        let data = ocr_catalog();
        doc.state.extensions.borrow_mut().snapshot = Some(Arc::new(
            Snapshot::parse(&serde_json::to_vec(&data).unwrap()).unwrap(),
        ));
        let local = capture_extension_copy(|| {
            start_with_runner(
                doc.window.0,
                &doc.state,
                sample_image(),
                origin,
                None,
                14,
                || None,
                |_, _, _| Ok(Some("LOCAL".into())),
            );
            test_wait_finished();
            poll_with_sequence(doc.window.0, || 14);
        });
        assert_eq!(local, vec!["LOCAL\0".encode_utf16().collect::<Vec<u16>>()]);
        let err = vec![Err(("runtime_fault", "OCR inference failed"))];
        assert!(run_peer(&doc, sample_image(), origin, data.clone(), err, false).is_empty());
        assert_eq!(
            silent_capture_toast::test_title(),
            crate::ui_text::text("toast-ocr-failed")
        );

        let masked = Image {
            pixels: [[200, 200, 200, 255], [0; 4]]
                .repeat(4)
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .into(),
            ..sample_image()
        };
        let expected = masked.pixels.clone();
        assert!(run_peer(&doc, masked, origin, data, vec![Ok("   \n  ")], false).is_empty());
        assert_eq!(
            silent_capture_toast::test_title(),
            crate::ui_text::text("toast-ocr-empty")
        );

        assert!(silent_capture_toast::pin_staged(doc.window.0, &doc.state));
        let docs = doc.state.new_pin.borrow();
        let list = docs.as_ref().expect("fallback must enqueue one pin");
        assert_eq!(
            (list.len(), list[0].capture_origin, &*list[0].image.pixels),
            (1, Some(origin), &*expected)
        );
        assert!(doc.state.capture_history.borrow().last_region.is_none());
        drop(docs);
        doc.state.new_pin.borrow_mut().take();

        doc.state.extensions.borrow_mut().snapshot = None;
        let probe = sample_image();
        let weak = probe.pixels.downgrade();
        start_with_runner(
            doc.window.0,
            &doc.state,
            probe,
            origin,
            None,
            19,
            || panic!("offline expiry probe must not connect"),
            |_, _, _| Ok(None),
        );
        test_wait_finished();
        poll_with_sequence(doc.window.0, || 19);
        silent_capture_toast::test_expire_now();
        assert!(!silent_capture_toast::test_snapshot().2 && weak.upgrade().is_none());
        #[cfg(any(not(feature = "scoped-tests"), feature = "test-capture"))]
        {
            use crate::desktop::quick_access_dock as dock;
            let _language = dock::test_notice_language();
            use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsWindowVisible};
            dock::enqueue(doc.window.0, &doc.state, sample_image(), origin, None, None).unwrap();
            let id = dock::test_card_ids()[0];
            let title = || {
                let notice = dock::test_notice(id).expect("card-local OCR feedback");
                assert!(IsWindowVisible(notice).as_bool());
                let (toast, _, staged) = silent_capture_toast::test_snapshot();
                assert!(!IsWindowVisible(toast).as_bool() && !staged);
                let mut buf = [0; 160];
                let n = GetWindowTextW(notice, &mut buf);
                String::from_utf16_lossy(&buf[..n as usize])
            };
            for (outcome, label, sequence, copied) in [
                (
                    Ok(None),
                    crate::ui_text::text("qa-notice-empty").to_owned(),
                    20,
                    false,
                ),
                (
                    Err(NativeOcrError::NoLanguagePack),
                    crate::ui_text::text("qa-notice-no-pack").to_owned(),
                    20,
                    false,
                ),
                (
                    Ok(Some("private".into())),
                    crate::ui_text::text("qa-notice-ocr-not-copied").to_owned(),
                    21,
                    false,
                ),
                (
                    Ok(Some("private".into())),
                    crate::ui_text::format1("qa-notice-ocr-done", "count", "7"),
                    20,
                    true,
                ),
            ] {
                let writes = capture_extension_copy(|| {
                    start_with_runner(
                        doc.window.0,
                        &doc.state,
                        sample_image(),
                        origin,
                        Some(id),
                        20,
                        || panic!("unexpected Loom connection"),
                        move |_, _, _| outcome,
                    );
                    assert!(title().contains(crate::ui_text::text("qa-notice-recognizing")));
                    test_wait_finished();
                    poll_with_sequence(doc.window.0, || sequence);
                });
                assert_eq!(writes.len(), usize::from(copied));
                if copied {
                    dock::test_print_notice(id, "quick-ocr");
                }
                assert!(title().starts_with(&label) && !title().contains("private"));
                assert!(!dock::test_delivery_pending(id));
            }
            // Reentrant replacement during clipboard publication cannot strand a spinner
            // or clear the progress of the new operation on that same card.
            for replace in [false, true] {
                let writes = capture_extension_copy(|| {
                    start_with_runner(
                        doc.window.0,
                        &doc.state,
                        sample_image(),
                        origin,
                        Some(id),
                        21,
                        || panic!("unexpected Loom connection"),
                        |_, _, _| Ok(Some("old".into())),
                    );
                    test_wait_finished();
                    poll_with_sequence(doc.window.0, || {
                        let ticket = crate::desktop::silent_capture_job::supersede();
                        if replace {
                            dock::finish_card(id, dock::Receipt::Saving(ticket));
                        }
                        21
                    });
                });
                assert!(writes.is_empty());
                assert_eq!(dock::test_notice(id).is_some(), replace);
                if replace {
                    assert!(title().contains(crate::ui_text::text("qa-notice-saving")));
                }
            }
        }
    });
}

#[test]
fn silent_ocr_rejects_later_external_copy_without_losing_pin_fallback() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = super::super::Apartment::new().unwrap();
        let _cleanup = Cleanup;
        let instance = crate::desktop::workspace_window_fixture::register();
        let data = ocr_catalog();
        let state = State::new(None, false).unwrap();
        state.extensions.borrow_mut().snapshot = Some(Arc::new(
            Snapshot::parse(&serde_json::to_vec(&data).unwrap()).unwrap(),
        ));
        let doc = DocumentWindow::create(instance, state, false).unwrap();
        for (expected, actual, reason) in [
            (41, 42, "toast-ocr-clipboard-changed"),
            (0, 0, "toast-ocr-copy-failed"),
        ] {
            let (id, server) = serve_ocr_bands(data.clone(), vec![Ok("old OCR result")], false);
            let writes = capture_extension_copy(|| {
                start_with_sequence(
                    doc.window.0,
                    &doc.state,
                    sample_image(),
                    POINT { x: 5, y: 7 },
                    expected,
                    || Some(Source::Fixed(id)),
                );
                test_wait_finished();
                poll_with_sequence(doc.window.0, || actual);
            });
            server.join().unwrap();
            assert!(
                writes.is_empty(),
                "clipboard sequence {expected} -> {actual}"
            );
            assert_eq!(silent_capture_toast::test_snapshot().1, Tone::Warning);
            assert_eq!(
                silent_capture_toast::test_title(),
                crate::ui_text::text(reason)
            );
            assert!(silent_capture_toast::pin_staged(doc.window.0, &doc.state));
            let pins = doc.state.new_pin.borrow_mut().take().unwrap();
            assert_eq!(pins.len(), 1);
            assert_eq!(&*pins[0].image.pixels, &*sample_image().pixels);
        }
    });
}
