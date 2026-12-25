//! Resolve card actions on the UI thread against the current host and egress policy.
use super::*;
pub(in crate::desktop) unsafe fn poll_application(
    app: &mut Application,
    visible: bool,
) -> Result<()> {
    // A tutorial outlives its initial pin. Its copy must not silently enter capture archives.
    crate::desktop::sop_capture_session::poll();
    if let Some(img) = crate::desktop::sop_review_window::take_pending_pin() {
        let result = PreparedDocument::from_image(img, true).and_then(|mut doc| {
            doc.edit_on_open = true;
            doc.record_history = false;
            doc.ordinary_capture = false;
            app.add_prepared(vec![doc], visible)
        });
        crate::desktop::sop_review_window::pin_result(result.is_ok());
    }
    let Some(host) = app.documents.iter().find(|d| d.is_alive()) else {
        return Ok(());
    };
    let host_hwnd = host.window.0;
    let host_state_rc = (host_hwnd, host.state.unit_id.clone());
    let protected = host.state.force_redaction();
    quick_access_dock::poll_workers(host_hwnd, protected);

    let actions = quick_access_dock::take_actions();
    for action in actions {
        if let DockAction::RunOcr { id, .. }
        | DockAction::QuickSave { id, .. }
        | DockAction::CopyImage { id, .. }
        | DockAction::CopyQr { id, .. } = &action
        {
            if protected {
                quick_access_dock::finish_card(*id, quick_access_dock::Receipt::ReviewRequired);
                continue;
            }
        }
        match action {
            DockAction::PromoteToPin {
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
                if let Ok(mut doc) = PreparedDocument::from_image(image, true) {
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
                    if let Err(err) = app.add_prepared(vec![doc], visible) {
                        eprintln!("native-qa-promote: {err}");
                    }
                }
            }
            DockAction::RunOcr { id, image, origin } => {
                if let Some(doc) = app
                    .documents
                    .iter()
                    .find(|d| d.is_alive() && d.state.unit_id == host_state_rc.1)
                {
                    crate::desktop::silent_ocr_job::start_card(
                        doc.window.0,
                        &doc.state,
                        image,
                        origin,
                        id,
                    );
                }
            }
            DockAction::QuickSave { id, image, origin } => {
                if let Some(doc) = app
                    .documents
                    .iter()
                    .find(|d| d.is_alive() && d.state.unit_id == host_state_rc.1)
                {
                    crate::desktop::silent_quick_save::start_card(
                        doc.window.0,
                        &doc.state,
                        image,
                        origin,
                        Some(id),
                    );
                }
            }
            DockAction::VaultExport {
                image,
                origin,
                unit,
                meta,
            } => {
                if let Some(doc) = app
                    .documents
                    .iter()
                    .find(|d| d.is_alive() && d.state.unit_id == host_state_rc.1)
                {
                    if doc.state.force_redaction()
                        && doc.state.vault_export_prefs.borrow().is_configured()
                    {
                        // Review the selected card, never an unrelated resident window.
                        let mut pin = PreparedDocument::from_image(image, true)?;
                        pin.capture_origin = Some(origin);
                        pin.record_history = false;
                        pin.ordinary_capture = false;
                        let index = app.documents.len();
                        app.add_prepared(vec![pin], visible)?;
                        if let Some(pin) = app
                            .documents
                            .get(index)
                            .filter(|p| p.is_alive() && p.state.force_redaction())
                        {
                            crate::desktop::vault_export::start_pin(pin.window.0, &pin.state);
                        }
                    } else {
                        crate::desktop::vault_export::start_image(
                            doc.window.0,
                            &doc.state,
                            image,
                            origin,
                            &unit,
                            meta.as_ref(),
                        );
                    }
                }
            }
            DockAction::CopyImage {
                id,
                sequence,
                image,
                beautify,
            } => {
                let Some(doc) = app.documents.iter().find(|d| {
                    d.is_alive() && d.state.unit_id == host_state_rc.1 && !d.state.force_redaction()
                }) else {
                    continue;
                };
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
                use quick_access_dock::Receipt;
                quick_access_dock::finish_card(
                    id,
                    if ok.is_ok() {
                        Receipt::QrCopied
                    } else {
                        Receipt::CopyFailed
                    },
                );
            }
        }
    }

    if let Some(item) = quick_access_dock::pop_recycle() {
        match app.start_quick_access_recycle(item.unit.clone(), item.image.clone(), item.origin) {
            Ok(true) => {}
            Ok(false) => quick_access_dock::push_front_recycle(item),
            Err(err) => eprintln!("native-qa-recycle: {err}"),
        }
    }
    Ok(())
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
            let canvas = app.documents[before].state.canvas.borrow();
            let source = canvas.capture_source().unwrap();
            assert_eq!(source.is_long_capture(), long);
            if long {
                assert_eq!(source.metadata()["sourceRect"]["h"], 48.0);
            }
        }
    });
}
