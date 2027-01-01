//! Explicit Live selection requests reuse frozen selection without replacing documents; Application starts the session after the message callback.
use super::*;
pub(in crate::desktop) const COMMAND: usize = 0x106b;
pub(in crate::desktop) const WINDOW: usize = 0x106c;
#[path = "live_window_picker.rs"]
mod picker;
#[path = "capture_live_selection.rs"]
mod selection;
pub(in crate::desktop) enum Request {
    Region(RECT),
    Window(
        crate::live_window_target::Target,
        Option<crate::desktop::capture_window_meta::Meta>,
    ),
    WindowRegion(
        crate::live_window_target::Target,
        crate::live_window_target::region::Crop,
        Option<crate::desktop::capture_window_meta::Meta>,
    ),
}
pub(in crate::desktop) fn available(state: &State) -> bool {
    exclusive_available(state)
        && state
            .live_request
            .try_borrow()
            .is_ok_and(|request| request.is_none())
        && super::super::tool_panel_availability::Availability::capture(state)
            .is_some_and(|value| value.allows(NEW_PIN))
}
pub(in crate::desktop) fn hotkey_available(state: &State) -> bool {
    super::hotkey_available(state)
        && state
            .live_request
            .try_borrow()
            .is_ok_and(|request| request.is_none())
        && super::super::tool_panel_availability::Availability::hotkey_capture(state)
            .is_some_and(|value| value.allows(NEW_PIN))
}
pub(in crate::desktop) unsafe fn start(hwnd: HWND, state: &State) {
    start_with(hwnd, state, false, false);
}
pub(in crate::desktop) unsafe fn start_from_hotkey(hwnd: HWND, state: &State) {
    start_with(hwnd, state, false, true);
}
pub(in crate::desktop) unsafe fn start_window(hwnd: HWND, state: &State) {
    start_with(hwnd, state, true, false);
}
unsafe fn start_with(hwnd: HWND, state: &State, window: bool, allow_popup: bool) {
    let ok = if allow_popup {
        hotkey_available(state)
    } else {
        available(state)
    };
    if !ok {
        return;
    }
    let Some(_capture) = super::super::file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let _dialog = if allow_popup && state.modals.is_popup_flag(&state.file_dialog) {
        None
    } else {
        let Some(guard) = super::super::file_dialog::Guard::begin(&state.file_dialog) else {
            return;
        };
        Some(guard)
    };
    let _suspend_popup = allow_popup.then(|| state.modals.suspend_popup());
    crate::desktop::capture_countdown::cancel();
    let _qa_suspend = crate::desktop::quick_access_dock::CaptureSuspendGuard::enter();
    let result = (|| -> Result<()> {
        state.canvas.borrow_mut().cancel_gesture();
        if !GetCapture().is_invalid() {
            let _ = ReleaseCapture();
        }
        if window {
            if let Some(target) = picker::select(hwnd)? {
                if IsWindow(Some(hwnd)).as_bool() && !state.exit_requested.get() {
                    let naming = crate::desktop::capture_window_meta::window(
                        &state.naming.borrow(),
                        &target,
                    );
                    *state.live_request.borrow_mut() = Some(Request::Window(target, naming));
                }
            }
            return Ok(());
        }
        let selected = {
            let _hidden = Hidden::for_state(hwnd, state);
            DwmFlush()?;
            let _archive =
                crate::desktop::export_image_autosave::Selector::enter(&state.image_archive);
            selection::select()?
        };
        let Some(mut request) = selected else {
            return Ok(());
        };
        if IsWindow(Some(hwnd)).as_bool() && !state.exit_requested.get() {
            if let Request::Window(t, hint) | Request::WindowRegion(t, _, hint) = &mut request {
                *hint = crate::desktop::capture_window_meta::window(&state.naming.borrow(), t);
            }
            *state.live_request.borrow_mut() = Some(request);
        }
        Ok(())
    })();
    if let Err(error) = result {
        if IsWindow(Some(hwnd)).as_bool() {
            crate::desktop::modal_message::show(
                Some(hwnd),
                &HSTRING::from(crate::ui_text::format1(
                    "capture-live-failed",
                    "error",
                    error.message(),
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_bounds_and_pending_or_modal_requests_are_rejected() {
        let rect = RECT {
            left: -1920,
            top: -100,
            right: -1820,
            bottom: -50,
        };
        let state = State::new(None, true).unwrap();
        assert!(available(&state));
        *state.live_request.borrow_mut() = Some(Request::Region(rect));
        assert!(!available(&state));
        state.live_request.borrow_mut().take();
        state.file_dialog.set(true);
        assert!(!available(&state));
    }
}
