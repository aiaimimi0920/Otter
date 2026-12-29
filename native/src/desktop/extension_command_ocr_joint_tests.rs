//! Hidden native OCR controls through the real, isolated Loom extension bridge.
use super::*;
use crate::desktop::{
    clipboard, edit_extension_toolbar as toolbar, pin_egress_ocr::Proof, tool_panel,
};
use std::{io::Read, path::PathBuf, sync::atomic::AtomicBool};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

#[path = "extension_command_ocr_cancel_probe.rs"]
mod cancel_probe;
#[path = "extension_command_translation_joint.rs"]
mod translation_joint;

fn gate(root: &std::path::Path, sent: &str, expected: &str) {
    std::fs::File::create_new(root.join(sent)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    while !root.join(expected).is_file() {
        assert!(
            Instant::now() < deadline,
            "missing catalog phase {expected}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn verify_result(state: &State, stamp: &crate::editor::DocumentStamp, data: &Value) {
    let doc = state.extension_document.borrow();
    let attachment = doc
        .store
        .items()
        .iter()
        .find(|item| item.attachment.type_id() == "neuro.official/ocr.result.v1")
        .expect("real Loom OCR attachment not committed");
    let payload = attachment.attachment.payload().unwrap();
    assert!(
        payload["fullText"] == data["expectedText"],
        "wrong OCR text"
    );
    assert_eq!(payload["sourceWidth"], data["width"]);
    assert_eq!(payload["sourceHeight"], data["height"]);
    assert_eq!(
        payload["textBlocks"].as_array().unwrap().len() as u64,
        data["blocks"].as_u64().unwrap()
    );
    let canvas = state.canvas.borrow();
    assert!(canvas
        .extension_views
        .as_ref()
        .unwrap()
        .active(&canvas, None, false));
    assert!(stamp.matches(&canvas.editor));
}

unsafe fn request_review(fixture: &Fixture) {
    let doc = &fixture.documents[0];
    tool_panel::prepare(doc.panel.0, fixture.state()).unwrap();
    let button = GetDlgItem(Some(doc.panel.0), toolbar::FIRST as i32).unwrap();
    assert!(IsWindowEnabled(button).as_bool());
    SendMessageW(button, BM_CLICK, None, None);
    let mut message = MSG::default();
    assert!(PeekMessageW(
        &mut message,
        Some(doc.window.0),
        tool_panel::EXECUTE,
        tool_panel::EXECUTE,
        PM_REMOVE
    )
    .as_bool());
    // Replace only the interactive menu picker, not command routing or authorization.
    let mut opened = false;
    toolbar::execute_with(
        doc.window.0,
        fixture.state(),
        message.wParam.0,
        |_, _, options| {
            opened = true;
            assert_eq!(options.len(), 1);
            assert_eq!(options[0].label, "Recognize without copying");
            assert!(options[0].enabled);
            Ok(Some(0))
        },
    )
    .unwrap();
    assert!(opened, "OCR review menu did not open");
    assert_eq!(
        requested_command(fixture.state()).as_deref(),
        Some(toolbar::OCR_REVIEW)
    );
}

unsafe fn verify_review(
    mut fixture: Fixture,
    identity: crate::loom_bridge_identity::Identity,
    data: &Value,
) {
    let stamp = fixture.state().canvas.borrow().editor.document_stamp();
    {
        let doc = fixture.state().extension_document.borrow();
        assert!(doc.store.items().is_empty() && doc.egress_ocr.is_none());
    }
    let started = Instant::now();
    let copies = clipboard::capture_extension_copy(|| {
        request_review(&fixture);
        fixture
            .owner
            .process_with(&fixture.documents, &Default::default(), || {
                Source::Fixed(identity)
            });
        fixture.finish();
    });
    assert!(copies.is_empty(), "review unexpectedly copied OCR text");
    let state = fixture.state();
    assert_eq!(state.extension_notices.borrow().live_unscoped_count(), 0);
    verify_result(state, &stamp, data);
    assert!(crate::desktop::sensitive_review::eligible(state));
    let doc = state.extension_document.borrow();
    let [item] = doc.store.items() else {
        panic!("review must commit exactly one fresh attachment");
    };
    assert_eq!(doc.revision(), Some(0));
    assert_eq!(item.attachment.revision(), 1);
    let payload = Proof::fresh_payload(state, &doc).expect("review lost fresh OCR proof");
    assert!(std::ptr::eq(payload, item.attachment.payload().unwrap()));
    assert!(
        payload["textBlocks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|block| block["text"].as_str().unwrap())
            .eq(data["expectedText"].as_str().unwrap().lines()),
        "wrong review text blocks"
    );
    eprintln!(
        "ocr_review_ms={} clipboard_writes=0",
        started.elapsed().as_millis()
    );
    eprintln!("ocr_review_without_copy=true");
}

#[test]
#[ignore = "requires the signed OCR plugin in an isolated Loom daemon and a synthetic PNG"]
fn real_loom_ocr_button_uploads_and_commits_attachment() {
    let input = PathBuf::from(std::env::var_os("OTTER_OCR_JOINT_INPUT").unwrap());
    assert!(input.is_absolute());
    let mut raw = Vec::new();
    std::fs::File::open(&input)
        .unwrap()
        .take(4097)
        .read_to_end(&mut raw)
        .unwrap();
    assert!(raw.len() <= 4096);
    let data: Value = serde_json::from_slice(&raw).unwrap();
    let manifest = PathBuf::from(data["manifest"].as_str().unwrap());
    let image = PathBuf::from(data["image"].as_str().unwrap());
    assert!(manifest.is_absolute() && image.is_absolute());
    let expected = data["expectedText"].as_str().unwrap();
    let identity = crate::loom_discovery::Config::from_lookup(|name| {
        (name == "LOOM_MANIFEST_PATH").then(|| manifest.clone().into_os_string())
    })
    .load()
    .unwrap();
    let install = data["catalogGate"].as_str().map(PathBuf::from);
    let directory = thread::spawn({
        let identity = identity.clone();
        let install = install.clone();
        move || {
            let cancel = AtomicBool::new(false);
            if let Some(root) = &install {
                assert!(root.is_absolute() && root.is_dir());
                // Catalog compatibility is conditional on a live, OCR-text-capable Otter.
                let connected =
                    crate::loom_extension_session::Session::open(&identity, &cancel).unwrap();
                assert!(connected.supports_ocr_text());
                assert_eq!(
                    extension_command_route::local_status(connected.snapshot()).1,
                    "pin-local-none"
                );
                gate(root, "connected", "enabled");
            }
            let session = crate::loom_extension_session::Session::open(&identity, &cancel).unwrap();
            if install.is_some() {
                assert_eq!(
                    extension_command_route::local_status(session.snapshot()).1,
                    "pin-local-both"
                );
            }
            session.snapshot_handle().unwrap()
        }
    })
    .join()
    .unwrap();
    unsafe {
        let mut fixture = Fixture::with_image(directory.clone(), || {
            crate::image_decode::Image::open(&image).unwrap()
        });
        let stamp = fixture.state().canvas.borrow().editor.document_stamp();
        let original = fixture.state().extension_document.borrow().store.stamp();
        let started = Instant::now();
        let discarded = clipboard::capture_extension_copy(|| {
            fixture.begin_overlay(false, identity.clone());
            // Stop at the real model's Apply packet, not at the earlier input/image requests.
            let end = Instant::now() + Duration::from_secs(12);
            loop {
                let pending = fixture
                    .owner
                    .pending
                    .as_ref()
                    .expect("OCR ended before Apply");
                if pending.job.request_pending() {
                    if pending.job.apply_pending() {
                        eprintln!("ocr_cold_apply_ms={}", started.elapsed().as_millis());
                        break;
                    }
                    fixture.tick();
                }
                assert!(Instant::now() < end, "real OCR result did not reach Apply");
                thread::sleep(Duration::from_millis(2));
            }
            let flag = fixture
                .owner
                .pending
                .as_ref()
                .unwrap()
                .intent
                .cancel
                .clone();
            assert!(
                available(fixture.state(), false),
                "repeat OCR must remain reachable"
            );
            fixture.toggle_overlay(false);
            assert!(flag.load(Ordering::Acquire), "repeat OCR did not cancel");
            fixture.finish();
        });
        assert!(discarded.is_empty());
        assert!(original.matches(&fixture.state().extension_document.borrow().store));
        // Capture only the UTF-16 payload at the OS clipboard boundary, after the authority fence.
        let retried = Instant::now();
        let copies = clipboard::capture_extension_copy(|| {
            fixture.begin_overlay(false, identity.clone());
            fixture.finish();
        });
        verify_result(fixture.state(), &stamp, &data);
        let clipboard = format!("{}\0", expected.replace('\n', "\r\n"));
        assert_eq!(copies, [clipboard.encode_utf16().collect::<Vec<_>>()]);
        eprintln!(
            "ocr_correct_overlay_ms={} ocr_retry_ms={}",
            started.elapsed().as_millis(),
            retried.elapsed().as_millis()
        );
    }
    if install.is_some() {
        unsafe {
            // A new pin cannot reuse the first button's committed OCR or its proof.
            let fixture = Fixture::with_image(directory.clone(), || {
                crate::image_decode::Image::open(&image).unwrap()
            });
            verify_review(fixture, identity.clone(), &data);
        }
    }
    if let Some(probe) = data.get("inflightCancel") {
        unsafe {
            cancel_probe::verify(probe, directory.clone(), identity.clone(), &image, expected)
        };
    }
    if data["translationLocal"] == true || data["translationAuto"] == true {
        let recovery = data["translationRecovery"].as_str().map(PathBuf::from);
        unsafe {
            translation_joint::verify(
                directory,
                identity.clone(),
                &image,
                expected,
                recovery.as_deref(),
                data["translationAuto"] == true,
                data["translationSafetyNotice"] == true,
            )
        };
    }
    if let Some(root) = install {
        gate(&root, "recognized", "disabled");
        thread::spawn(move || {
            let session =
                crate::loom_extension_session::Session::open(&identity, &AtomicBool::new(false))
                    .unwrap();
            assert_eq!(
                extension_command_route::local_status(session.snapshot()).1,
                "pin-local-none"
            );
        })
        .join()
        .unwrap();
    }
}
