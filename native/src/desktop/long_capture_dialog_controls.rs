//! Scrolling-capture control projection/task waits; disabled buttons do not replace admission checks at command execution.
use super::*;
pub(super) unsafe fn prepare_recording(
    rect: RECT,
    capture_owner: &std::rc::Rc<Cell<bool>>,
    prefs: otter_core::wave3_prefs::LongCapturePrefs,
    gate: long_capture_source::SampleGate,
) -> Result<(Input, Region)> {
    let region = Region {
        left: rect.left,
        top: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    };
    let (job, target) = long_capture_source::start_recording_with_prefs(region, prefs, gate)
        .map_err(|error| match error.as_str() {
            long_capture_source::scroll::TARGET_COVERED => {
                Error::new(E_FAIL, tr("long-capture-covered"))
            }
            long_capture_source::scroll::OUTSIDE_TARGET
            | "Cannot auto-scroll an Otter window"
            | "Scroll target is not visible" => Error::new(E_FAIL, tr("long-capture-one-window")),
            _ => Error::new(E_FAIL, error),
        })?;
    let region = target.region();
    let mut input = Input::new(job, region, Axis::Vertical, capture_owner, Some(target));
    input.recording = input.recording.with_panoramic(prefs);
    Ok((input, region))
}
#[cfg(test)]
pub(in crate::desktop::capture_input) unsafe fn show_recording(
    owner: HWND,
    rect: RECT,
    capture_owner: &std::rc::Rc<Cell<bool>>,
    current: &mut otter_core::wave3_prefs::LongCapturePrefs,
) -> Result<Option<Output>> {
    let (input, region) = prepare_recording(rect, capture_owner, *current, Default::default())?;
    let result = run(owner, &input);
    *current = input.recording.panoramic_prefs();
    Ok(output(&input, region, result?))
}
pub(super) fn output(input: &Input, region: Region, image: Option<Image>) -> Option<Output> {
    let snapshot = input.job.borrow().snapshot();
    image.map(|image| Output {
        image,
        axis: snapshot.axis,
        direction: snapshot.direction,
        spatial_position: snapshot.spatial_position,
        frame_count: snapshot.frame_count,
        source_region: region,
    })
}

pub(super) unsafe fn run(owner: HWND, input: &Input) -> Result<Option<Image>> {
    if input.recording.enabled() {
        return overlay::run(owner, input);
    }
    let template = layout::template();
    let result = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(input as *const _ as isize),
    );
    input.recording.cancel();
    input.job.borrow_mut().cancel();
    if result == -1 {
        return Err(Error::from_win32());
    }
    if let Some(error) = input.error.borrow_mut().take() {
        return Err(Error::new(E_FAIL, error));
    }
    Ok(input.output.borrow_mut().take())
}
pub(super) unsafe fn route_theme(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    input: &Input,
) -> Option<isize> {
    use crate::desktop::modal_shell;
    if message == WM_INITDIALOG {
        if let Err(error) = modal_shell::bind_profile(hwnd, input.theme) {
            abort_error(hwnd, input, "long-capture-start-failed", error);
            return Some(1);
        }
        return None;
    }
    if message == WM_DESTROY {
        modal_shell::unbind_profile(hwnd);
        // Result delivery may wait for a free mailbox. Desktop visibility must not.
        if let Some(icons) = input.finish.icons.take() {
            drop(icons);
            // The modeless recorder has no HWND owner; wake the owning UI thread.
            if let Err(error) = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0)) {
                eprintln!("native-long-capture-wake: {error}");
            }
        }
        return None;
    }
    if input.modeless.get() && input.recording.has_panoramic() {
        if matches!(message, WM_SETTINGCHANGE | WM_THEMECHANGED)
            && input.theme == neuro_mini_ui::theme::Preference::System
        {
            overlay::refresh_system_theme(hwnd);
        }
        if message == WM_CTLCOLORBTN && wp.0 != 0 {
            return Some(overlay::sidecar_ui::button_background(hwnd, wp));
        }
        return overlay::navigation::message(hwnd, message, wp, lp, input);
    }
    if input.modeless.get() {
        return None;
    }
    let preview_guard = (message == WM_DRAWITEM && wp.0 == 104).then(|| input.preview.borrow());
    let preview_ref = preview_guard.as_ref().and_then(|g| g.as_ref());
    let auto_on = (message == WM_DRAWITEM)
        .then(|| input.automatic.borrow().running())
        .unwrap_or(false);
    layout::handle_modal_theme(hwnd, message, wp, lp, preview_ref, auto_on)
}
pub(super) unsafe fn abort_error(
    hwnd: HWND,
    input: &Input,
    id: &str,
    error: impl std::fmt::Display,
) {
    *input.error.borrow_mut() = Some(crate::ui_text::format1(id, "error", error.to_string()));
    close(hwnd, input);
}
pub(super) unsafe fn status_error(hwnd: HWND, id: &str, error: impl std::fmt::Display) {
    status(
        hwnd,
        &crate::ui_text::format1(id, "error", error.to_string()),
    );
}
use crate::long_capture::{Error as CaptureError, Snapshot};
/// Modals and recording overlays share message boundaries; errors exit through actual window types without leaving modeless loops.
pub(super) unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> isize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle(hwnd, message, wp, lp)
    }))
    .unwrap_or_else(|_| {
        let pointer = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *const Input;
        if let Some(input) = pointer.as_ref() {
            if let Ok(mut error) = input.error.try_borrow_mut() {
                *error = Some(crate::ui_text::text("long-capture-internal-error").into());
            }
            overlay::end(hwnd, input, 0);
        }
        1
    })
}
pub(super) unsafe fn status(hwnd: HWND, text: &str) {
    let _ = SetDlgItemTextW(hwnd, 103, &HSTRING::from(text));
    if let Ok(ctl) = GetDlgItem(Some(hwnd), 103) {
        let mut r = RECT::default();
        if GetWindowRect(ctl, &mut r).is_ok() {
            let _ = windows::Win32::Graphics::Gdi::MapWindowPoints(
                None,
                Some(hwnd),
                std::slice::from_raw_parts_mut((&mut r as *mut RECT).cast::<POINT>(), 2),
            );
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), Some(&r), true);
        }
    }
    overlay::refresh(hwnd);
}
pub(super) unsafe fn capture_error(
    hwnd: HWND,
    input: &Input,
    snapshot: Snapshot,
    error: CaptureError,
) {
    match error {
        CaptureError::UnconfirmedEdges => {
            if !input.recording.running() {
                status(hwnd, crate::ui_text::text("long-capture-confirm-edges"));
            }
        }
        CaptureError::ChangedEdges => {
            status(hwnd, crate::ui_text::text("long-capture-edges-changed"))
        }
        CaptureError::CrossAxis if input.recording.enabled() => {
            status(hwnd, crate::ui_text::text("long-capture-axis-changed"))
        }
        CaptureError::DocumentLimit => {
            if snapshot.frame_count == 1
                || snapshot.confirmed_edges.is_some()
                || snapshot.spatial_position.is_some()
            {
                status(hwnd, crate::ui_text::text("long-capture-size-limit"));
            } else {
                status(hwnd, crate::ui_text::text("long-capture-selection-limit"));
            }
        }
        other => status(
            hwnd,
            &crate::ui_text::format1("long-capture-finish-error", "error", format!("{other:?}")),
        ),
    }
}
pub(super) unsafe fn frame_status(hwnd: HWND, input: &Input, count: usize) {
    if input.recording.enabled() {
        // Per-frame replies refresh previews only; start, completion, stop, and error boundaries update headings.
        overlay::refresh(hwnd);
    } else {
        let message = if input.job.borrow().can_scroll() {
            "long-capture-frame-count"
        } else {
            "long-capture-frame-count-manual"
        };
        status(hwnd, &crate::ui_text::format1(message, "count", count));
    }
}
pub(super) unsafe fn controls(hwnd: HWND, input: &Input, busy: bool) {
    movement::controls(hwnd, input, busy);
    if !input.modeless.get() {
        recording::update_control(hwnd, input, busy);
    }
    let scroll = input.job.borrow().can_scroll();
    let running = input.automatic.borrow().running() || input.recording.running();
    let finishing = input.finish.pending();
    if input.recording.has_panoramic() {
        use overlay::sidecar_ui::{ID_SC_1D, ID_SC_CROP};
        let two_d = input.recording.panoramic_prefs().last_mode
            == otter_core::wave3_prefs::LongCaptureMode::Panoramic2D;
        for id in ID_SC_1D..=ID_SC_CROP {
            if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
                let _ = EnableWindow(
                    ctl,
                    !finishing && !input.recording.finalized() && (id != ID_SC_CROP || two_d),
                );
            }
        }
    }
    if input.modeless.get() {
        if let Ok(control) = GetDlgItem(Some(hwnd), 1) {
            let _ = EnableWindow(control, !finishing);
        }
        return;
    }
    for id in [101, 102, 105, 107] {
        if let Ok(control) = GetDlgItem(Some(hwnd), id) {
            let _ = EnableWindow(
                control,
                !finishing
                    && !busy
                    && (!running || (id == 102 && input.recording.enabled()))
                    && (!matches!(id, 105 | 107) || scroll),
            );
        }
    }
    if let Ok(control) = GetDlgItem(Some(hwnd), 1) {
        let _ = EnableWindow(control, !finishing);
    }
    let direction = match (input.axis, input.forward.get()) {
        (Axis::Vertical, true) => crate::ui_text::text("long-capture-down"),
        (Axis::Vertical, false) => crate::ui_text::text("long-capture-up"),
        (Axis::Horizontal, true) => crate::ui_text::text("long-capture-right"),
        (Axis::Horizontal, false) => crate::ui_text::text("long-capture-left"),
    };
    let _ = SetDlgItemTextW(
        hwnd,
        107,
        &HSTRING::from(if input.recording.enabled() {
            crate::ui_text::text("long-capture-auto-direction")
        } else {
            direction
        }),
    );
    if let Ok(control) = GetDlgItem(Some(hwnd), 106) {
        let _ = EnableWindow(control, !finishing && scroll && (running || !busy));
    }
    let _ = SetDlgItemTextW(
        hwnd,
        106,
        &HSTRING::from(if input.automatic.borrow().running() {
            crate::ui_text::text("long-capture-auto-stop")
        } else {
            crate::ui_text::text("long-capture-auto")
        }),
    );
}
pub(super) unsafe fn clear_preview(hwnd: HWND, input: &Input) {
    input.preview.borrow_mut().take();
    if let Ok(control) = GetDlgItem(Some(hwnd), 104) {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(control), None, true);
    }
}
pub(super) unsafe fn waiting(hwnd: HWND, input: &Input) {
    if !input.automatic.borrow().running() && !input.recording.enabled() {
        clear_preview(hwnd, input);
    }
    controls(hwnd, input, true);
    if !input.recording.enabled() {
        if input.automatic.borrow().running() {
            let count = input.job.borrow().snapshot().frame_count;
            status(
                hwnd,
                &crate::ui_text::format1("long-capture-auto-progress", "count", count),
            );
        } else {
            status(hwnd, crate::ui_text::text("long-capture-processing"));
        }
    }
    if SetTimer(Some(hwnd), TIMER, 50, None) == 0 {
        *input.error.borrow_mut() =
            Some(crate::ui_text::text("long-capture-worker-wait-failed").into());
        close(hwnd, input);
    }
}
pub(super) unsafe fn request_auto(hwnd: HWND, input: &Input) {
    if !input
        .automatic
        .borrow_mut()
        .request(std::time::Instant::now())
    {
        controls(hwnd, input, false);
        status(hwnd, crate::ui_text::text("long-capture-auto-limit"));
        return;
    }
    let result = input.job.borrow_mut().scroll_capture(input.forward.get());
    if result.is_ok() {
        waiting(hwnd, input);
    } else {
        input.automatic.borrow_mut().stop();
        controls(hwnd, input, false);
        status(hwnd, crate::ui_text::text("long-capture-auto-failed"));
    }
}
