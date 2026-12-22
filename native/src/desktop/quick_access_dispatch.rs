//! Resolve card actions on the UI thread against the current host and egress policy.
use super::*;
pub(in crate::desktop) unsafe fn poll_application(
    app: &mut Application,
    visible: bool,
) -> Result<()> {
    let Some(host) = app.documents.iter().find(|d| d.is_alive()) else {
        return Ok(());
    };
    let host_hwnd = host.window.0;
    let host_state_rc = (host_hwnd, host.state.unit_id.clone());
    let protected = host.state.force_redaction();
    quick_access_dock::poll_workers(host_hwnd, protected);
    crate::desktop::sop_capture_session::poll();
    if let Some(img) = crate::desktop::sop_review_window::take_pending_pin() {
        if let Ok(mut doc) = PreparedDocument::from_image(img, true) {
            doc.edit_on_open = true;
            doc.ordinary_capture = true;
            if let Err(err) = app.add_prepared(vec![doc], visible) {
                eprintln!("native-sop-open-pin: {err}");
            }
        }
    }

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
                        session_meta: None,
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
