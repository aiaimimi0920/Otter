//! Resolve card actions on the UI thread against the current host and egress policy.
use super::*;
use quick_access_dock::{finish_card, Receipt};

// Promotion opens the editor. Every other card action publishes unedited data.
fn requires_review(action: &DockAction, protected: bool) -> bool {
    protected && !matches!(action, DockAction::PromoteToPin { .. })
}

pub(in crate::desktop) unsafe fn poll_application(
    app: &mut Application,
    visible: bool,
) -> Result<()> {
    // A tutorial outlives its initial pin. Its copy must not silently enter capture archives.
    crate::desktop::sop_capture_session::poll();
    crate::desktop::sop_review_window::transfer::open_pending(app, visible);
    if let Some(img) = crate::desktop::sop_review_window::take_pending_pin() {
        let result = img
            .prepare()
            .and_then(|doc| app.add_prepared(vec![doc], visible));
        crate::desktop::sop_review_window::pin_result(result.is_ok());
    }
    let Some(host) = app.documents.iter().find(|d| d.is_alive()) else {
        quick_access_dock::clipboard_watch::stop();
        return Ok(());
    };
    let host_hwnd = host.window.0;
    let host_unit = host.state.unit_id.clone();
    let protected = host.state.force_redaction();
    quick_access_dock::clipboard_watch::poll(host_hwnd, &host.state);
    quick_access_dock::poll_workers(host_hwnd, protected);

    let actions = quick_access_dock::take_actions();
    for action in actions {
        let id = match &action {
            DockAction::RunOcr { id, .. }
            | DockAction::PinText { id, .. }
            | DockAction::CopyText { id, .. }
            | DockAction::QuickSave { id, .. }
            | DockAction::CopyImage { id, .. }
            | DockAction::CopyQr { id, .. }
            | DockAction::PromoteToPin { id, .. }
            | DockAction::VaultExport { id, .. } => *id,
        };
        let Some(doc) = app
            .documents
            .iter()
            .find(|d| d.is_alive() && d.state.unit_id == host_unit)
        else {
            if matches!(action, DockAction::PromoteToPin { .. }) {
                quick_access_dock::promote(id, || Err(E_HANDLE.into()));
            } else {
                finish_card(id, Receipt::Failed("qa-notice-host"));
            }
            continue;
        };
        if requires_review(&action, protected || doc.state.force_redaction()) {
            finish_card(id, Receipt::ReviewRequired);
            continue;
        }
        match action {
            DockAction::PinText { id, text, origin } => {
                use crate::desktop::paste_input::{deliver_at, Snapshot};
                // The existing paste job owns completion. Keep the source card available on failure.
                if deliver_at(
                    doc.window.0,
                    &doc.state,
                    Snapshot::Text(text.encode_utf16().collect()),
                    true,
                    origin,
                )
                .is_err()
                {
                    finish_card(id, Receipt::Failed("qa-notice-pin"));
                }
            }
            DockAction::CopyText { id, text } => {
                let result =
                    crate::desktop::clipboard::copy_full_text_checked(host_hwnd, &text, || {
                        IsWindow(Some(host_hwnd)).as_bool()
                    });
                finish_card(
                    id,
                    if result.is_ok() {
                        Receipt::TextCopied
                    } else {
                        Receipt::Failed("qa-notice-clipboard-write")
                    },
                );
            }
            DockAction::PromoteToPin {
                id,
                image,
                origin,
                center,
                edit,
                meta,
                session_meta,
            } => {
                let target = if center {
                    centered_origin(origin, image.width, image.height)
                } else {
                    origin
                };
                quick_access_dock::promote(id, || {
                    let mut doc = PreparedDocument::from_image(image, true)?;
                    doc.capture_origin = Some(target);
                    doc.edit_on_open = edit;
                    doc.record_history = false;
                    doc.ordinary_capture = true;
                    doc.capture_source = Some(crate::desktop::canvas::CaptureSource {
                        repeat: None,
                        naming: meta,
                        session_meta,
                        original_lease: None,
                        original: None,
                        reason: None,
                        downgraded: false,
                        display: None,
                        diagnostic: None,
                    });
                    app.add_prepared(vec![doc], visible)
                });
            }
            DockAction::RunOcr { id, image, origin } => {
                crate::desktop::silent_ocr_job::start_card(
                    doc.window.0,
                    &doc.state,
                    image,
                    origin,
                    id,
                );
            }
            DockAction::QuickSave { id, image, origin } => {
                crate::desktop::silent_quick_save::start_card(
                    doc.window.0,
                    &doc.state,
                    image,
                    origin,
                    Some(id),
                );
            }
            DockAction::VaultExport {
                id,
                image,
                origin,
                unit,
                meta,
            } => {
                crate::desktop::vault_export::start_card(
                    doc.window.0,
                    &doc.state,
                    image,
                    origin,
                    &unit,
                    meta.as_ref(),
                    id,
                );
            }
            DockAction::CopyImage {
                id,
                sequence,
                image,
                beautify,
            } => {
                let style = beautify.then(|| {
                    let mut s = crate::desktop::export::style::Snapshot::default();
                    s.beautify = Some(doc.state.appearance.active_beautify_settings());
                    s
                });
                quick_access_dock::start_copy_worker(id, sequence, image, style);
            }
            DockAction::CopyQr { id, text } => {
                let ok = crate::desktop::clipboard::copy_text_checked(host_hwnd, &text, &|| {
                    IsWindow(Some(host_hwnd)).as_bool()
                });
                quick_access_dock::finish_card(
                    id,
                    if ok.is_ok() {
                        Receipt::QrCopied
                    } else {
                        Receipt::Failed("qa-notice-clipboard-write")
                    },
                );
            }
        }
    }

    if let Some(item) = quick_access_dock::pop_recycle() {
        let image = item
            .payload
            .image()
            .expect("only direct captures are recycled");
        match app.start_quick_access_recycle(item.unit.clone(), image.clone(), item.origin) {
            Ok(true) => {}
            Ok(false) => quick_access_dock::push_front_recycle(item),
            Err(err) => {
                eprintln!("native-qa-recycle: {err}");
                let anchor = item.origin;
                if !quick_access_dock::recycle_failed(item) {
                    // An evicted card has no free slot. Never attach its error to another image.
                    use crate::desktop::silent_capture_toast::{show, Action, Tone};
                    show(
                        host_hwnd,
                        Some(anchor),
                        Tone::Warning,
                        crate::ui_text::text("qa-notice-recycle"),
                        "",
                        Action::None,
                        Some(2800),
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn quick_access_protected_card_allows_only_editor_promotion() {
    let id = 1;
    let origin = POINT::default();
    let image = || Image {
        width: 1,
        height: 1,
        pixels: vec![255; 4].into(),
    };
    let actions = [
        DockAction::CopyText {
            id,
            text: "sample".into(),
        },
        DockAction::PinText {
            id,
            text: "sample".into(),
            origin,
        },
        DockAction::RunOcr {
            id,
            origin,
            image: image(),
        },
        DockAction::QuickSave {
            id,
            origin,
            image: image(),
        },
        DockAction::CopyImage {
            id,
            image: image(),
            sequence: 1,
            beautify: false,
        },
        DockAction::CopyImage {
            id,
            image: image(),
            sequence: 1,
            beautify: true,
        },
        DockAction::CopyQr {
            id,
            text: "sample".into(),
        },
        DockAction::VaultExport {
            id,
            origin,
            image: image(),
            unit: crate::workspace_id::UnitId::parse("qa-test").unwrap(),
            meta: None,
        },
    ];
    for action in &actions {
        assert!(requires_review(action, true));
        assert!(!requires_review(action, false));
    }
    let pin = DockAction::PromoteToPin {
        id,
        origin,
        image: image(),
        center: false,
        edit: true,
        meta: None,
        session_meta: None,
    };
    assert!(!requires_review(&pin, true));
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn long_capture_quick_access_promotion_retains_capture_kind() {
    use crate::desktop::{
        capture_input::long_capture_dialog::Output,
        document_window::DocumentWindow,
        long_capture_source::Region,
        quick_access_input::{button_rect, CardButton},
        workspace_window_fixture as fixture, State,
    };
    use otter_core::wave3_prefs::{AfterCaptureAction, QuickAccessPrefs};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            unsafe { quick_access_dock::shutdown() };
        }
    }
    fixture::with_private_input_desktop(|| unsafe {
        let _reset = Reset;
        let inst = fixture::register();
        let doc = DocumentWindow::create(inst, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(inst, doc);
        for long in [true, false] {
            let host = &app.documents[0];
            host.state.quick_access_prefs.set(QuickAccessPrefs {
                after_capture: AfterCaptureAction::QuickAccess,
                ..Default::default()
            });
            let image = Image {
                width: 32,
                height: 96,
                pixels: vec![255; 32 * 96 * 4].into(),
            };
            if long {
                super::deliver_long_recording(
                    host.window.0,
                    &host.state,
                    Output {
                        image,
                        axis: None,
                        direction: None,
                        spatial_position: None,
                        frame_count: 3,
                        source_region: Region {
                            left: 20,
                            top: 20,
                            width: 32,
                            height: 48,
                        },
                    },
                )
                .unwrap();
            } else {
                quick_access_dock::enqueue(
                    host.window.0,
                    &host.state,
                    image,
                    POINT { x: 20, y: 20 },
                    None,
                    None,
                )
                .unwrap();
            }
            let card = quick_access_dock::test_snapshot().0[0];
            let id = quick_access_dock::test_card_ids()[0];
            let mut rc = RECT::default();
            GetClientRect(card, &mut rc).unwrap();
            let btn = button_rect(rc.right, rc.bottom, GetDpiForWindow(card), CardButton::Pin);
            let pt = POINT {
                x: (btn.left + btn.right) / 2,
                y: (btn.top + btn.bottom) / 2,
            };
            quick_access_dock::on_card_down(card, id, pt);
            quick_access_dock::on_card_up(card, id, pt, WPARAM(0));
            let before = app.documents.len();
            poll_application(&mut app, false).unwrap();
            assert_eq!(app.documents.len(), before + 1);
            assert!(quick_access_dock::test_card_ids().is_empty());
            let canvas = app.documents[before].state.canvas.borrow();
            let source = canvas.capture_source().unwrap();
            assert_eq!(source.is_long_capture(), long);
            if long {
                assert_eq!(source.metadata()["sourceRect"]["h"], 48.0);
            }
        }
    });
}
