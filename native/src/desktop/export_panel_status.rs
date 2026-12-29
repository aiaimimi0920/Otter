//! Preview completion, format and watermark status for the export modal.
use super::*;
pub(super) unsafe fn update(hwnd: HWND, p: &mut Panel) -> Result<bool> {
    let relaid_out = sync_layout(hwnd, p)?;
    if let Some((w, h)) = p.preview.extent() {
        label(hwnd, layout::PREVIEW_EXTENT, &format!("{w} × {h}"))?;
    }
    let previous_image = p.preview.thumbnail.is_some();
    let active = p.preview.poll() | remember::refresh(hwnd, p)?;
    if previous_image != p.preview.thumbnail.is_some() {
        let _ = InvalidateRect(
            Some(GetDlgItem(Some(hwnd), layout::PREVIEW_ID)?),
            None,
            false,
        );
    }
    let fmt = p.preview.desired;
    let prev_id = p.shown_format.map(layout::active_format_id);
    let next_id = layout::active_format_id(fmt);
    if prev_id != Some(next_id) {
        p.shown_format = Some(fmt);
        label(
            hwnd,
            layout::FORMAT_TAG,
            crate::ui_text::text(match fmt {
                Format::Jpeg(_) => "export-format-jpeg-hint",
                Format::WebpLossy(_) => "export-format-webp-hint",
                _ => "export-format-lossless-hint",
            }),
        )?;
        for id in prev_id.into_iter().chain(std::iter::once(next_id)) {
            if let Ok(btn) = GetDlgItem(Some(hwnd), id) {
                let _ = InvalidateRect(Some(btn), None, false);
            }
        }
    }
    if let Some(Ok(())) = &p.preview.result {
        p.settled_size_text = Some(p.preview.estimated_bytes.map_or_else(
            || crate::ui_text::text("export-preview-ready").into(),
            |bytes| crate::ui_text::format1("export-size-estimated", "bytes", bytes as f64),
        ));
        p.pending_since = None;
    }
    let msg = if let Some(err) = p.custom_status.as_ref() {
        err.clone()
    } else {
        match &p.preview.result {
            Some(Err(e)) => crate::ui_text::format1("export-size-failed", "error", e.as_str()),
            Some(Ok(_)) => p.settled_size_text.clone().unwrap_or_default(),
            None => {
                let debounce = p
                    .pending_since
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250));
                if debounce {
                    p.settled_size_text
                        .clone()
                        .unwrap_or_else(|| crate::ui_text::text("export-size-pending").into())
                } else {
                    crate::ui_text::text("export-size-pending").into()
                }
            }
        }
    };
    // Keep Export enabled across quick format/quality switches so IDOK never flashes disabled/enabled.
    let ok = p.beautify.valid_numbers(hwnd) && !matches!(p.preview.result, Some(Err(_)));
    if p.shown_ok_enabled != Some(ok) {
        p.shown_ok_enabled = Some(ok);
        if let Ok(btn) = GetDlgItem(Some(hwnd), IDOK.0) {
            let _ = EnableWindow(btn, ok);
            let _ = InvalidateRect(Some(btn), None, false);
        }
    }
    if p.shown_status_label != msg {
        p.shown_status_label = msg.clone();
        label(hwnd, layout::STATUS_LABEL_ID, &msg)?;
    }
    if active {
        if SetTimer(Some(hwnd), TIMER, 16, None) == 0 {
            return Err(windows::core::Error::from_win32());
        }
    } else {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    Ok(relaid_out)
}

pub(super) unsafe fn refresh_mark(hwnd: HWND, panel: &mut Panel) -> Result<()> {
    sync_invisible_label(hwnd, &panel.mark)?;
    panel.preview.mark(&panel.mark, &panel.resolve);
    panel.custom_status = None;
    panel.settled_size_text = None;
    panel.pending_since = Some(std::time::Instant::now());
    for ctl in [
        layout::WM_VIS_SWITCH,
        layout::WM_INV_SWITCH,
        layout::PREVIEW_ID,
    ] {
        if let Ok(w) = GetDlgItem(Some(hwnd), ctl) {
            let _ = InvalidateRect(Some(w), None, false);
        }
    }
    Ok(())
}

pub(super) unsafe fn sync_invisible_label(hwnd: HWND, mark: &Mark) -> Result<()> {
    let base = crate::ui_text::text("export-invisible-wm");
    let text = format!("{base} · {}", mark.invisible.algorithm.code());
    label(hwnd, layout::WM_INV_SWITCH, &text)
}

pub(super) unsafe fn sync_layout(hwnd: HWND, p: &mut Panel) -> Result<bool> {
    let flags = p.layout_flags();
    if p.applied_flags != Some(flags) {
        let geom = layout::apply_accordion(
            hwnd,
            flags,
            p.viewport.footer_y,
            p.slider.as_ref(),
            &p.beautify,
        );
        p.zoom.place(hwnd, flags.lossy);
        p.viewport.content(hwnd, geom)?;
        p.applied_flags = Some(flags);
        return Ok(true);
    }
    Ok(false)
}

/// Page outputs are always create-new. Do not restore an old overwrite consent
/// when switching back to single-file mode, even for an invalid page size.
pub(super) unsafe fn sync_overwrite(hwnd: HWND, panel: &mut Panel, click: bool) -> Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    let checkbox = GetDlgItem(Some(hwnd), layout::OVERWRITE_ID)?;
    let allowed = matches!(split::selection(hwnd, panel.preview.desired), Ok(None));
    let checked = SendMessageW(checkbox, BM_GETCHECK, None, None).0 == 1;
    panel.overwrite = allowed && (checked ^ click);
    if checked != panel.overwrite {
        SendMessageW(
            checkbox,
            BM_SETCHECK,
            Some(WPARAM(panel.overwrite as usize)),
            None,
        );
    }
    if IsWindowEnabled(checkbox).as_bool() != allowed {
        let _ = EnableWindow(checkbox, allowed);
    }
    Ok(())
}
