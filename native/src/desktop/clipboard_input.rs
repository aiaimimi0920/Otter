//! Canvas clipboard shortcuts and copy-timer routing; do not accumulate codecs or lifecycle logic in the main message entry point.
use super::State;
use crate::editor::Tool;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, SendMessageW, MSG, WM_APP, WM_KEYDOWN, WM_TIMER,
};

/// Rewritten by the thread-local `WH_GETMESSAGE` filter when `Ctrl+C` is pressed inside USER32's modal `MoveSize` loop.
pub(in crate::desktop) const MOVE_COPY: u32 = WM_APP + 0x675;

fn uncommitted_redaction(canvas: &super::canvas::Canvas) -> bool {
    canvas
        .editor
        .draft()
        .is_some_and(|d| matches!(d.tool, Tool::Mosaic | Tool::Blur))
        || canvas
            .selection_effect_preview
            .as_ref()
            .is_some_and(|s| matches!(s.tool, Tool::Mosaic | Tool::Blur))
        || canvas.erase_gesture.is_some()
}

unsafe fn start_copy_shortcut(hwnd: HWND, state: &State, lp: LPARAM, preserve_move_capture: bool) {
    if lp.0 & (1 << 30) != 0 {
        return;
    }
    if uncommitted_redaction(&state.canvas.borrow()) {
        // Never cancel an active redaction preview only to publish the unredacted pre-draft image.
        super::copy_job::cancel(state);
        return;
    }
    if !preserve_move_capture && !super::pin_window::animation::moving(state) {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        super::crop_input::preview::hide(state);
        let mut canvas = state.canvas.borrow_mut();
        if canvas.ruler.list.cancel() {
            canvas.ruler.clear();
        }
        canvas.cancel_gesture();
    }
    if state.pin_settings.borrow().is_layers_open() && super::pin_egress_shortcuts::eligible(state)
    {
        let nodes = state.canvas.borrow().editor.selected_scene_nodes();
        if !nodes.contains(&crate::editor::scene_tree::SceneNodeId::Root) {
            super::copy_job::cancel(state);
            super::pin_layer_tree_actions::enqueue(
                hwnd,
                state,
                super::pin_layer_tree_actions::DeferredLayerCommand::CopyClipboard(nodes),
            );
            return;
        }
    }
    super::copy_job::start(hwnd, state);
    let _ = InvalidateRect(Some(hwnd), None, false);
}

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_TIMER if wp.0 == super::ai_clipboard_handoff::TIMER => {
            super::ai_clipboard_handoff::poll(hwnd, state)
        }
        WM_TIMER if wp.0 == super::copy_job::TIMER => super::copy_job::poll(hwnd, state),
        MOVE_COPY => start_copy_shortcut(hwnd, state, lp, true),
        WM_KEYDOWN
            if wp.0 == 0x43
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && GetKeyState(VK_SHIFT.0 as i32) < 0 =>
        {
            if lp.0 & (1 << 30) == 0 {
                super::pin_export_zoom::command(hwnd, state);
            }
        }
        WM_KEYDOWN if wp.0 == 0x43 && GetKeyState(VK_CONTROL.0 as i32) < 0 => {
            start_copy_shortcut(hwnd, state, lp, false)
        }
        WM_KEYDOWN if wp.0 == 0x56 && GetKeyState(VK_CONTROL.0 as i32) < 0 => {
            super::paste_input::start(hwnd, state)
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

pub(in crate::desktop) unsafe fn is_edit_control(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let length = GetClassNameW(hwnd, &mut class) as usize;
    String::from_utf16_lossy(&class[..length])
        .to_ascii_lowercase()
        .contains("edit")
}

// Attached buttons still belong to the pin; text input retains text copy and does not become a global shortcut.
pub(super) unsafe fn translate(owner: HWND, message: &MSG) -> bool {
    if message.message != WM_KEYDOWN
        || !matches!(message.wParam.0, 0x43 | 0x56)
        || GetKeyState(VK_CONTROL.0 as i32) >= 0
        || is_edit_control(message.hwnd)
    {
        return false;
    }
    SendMessageW(
        owner,
        message.message,
        Some(message.wParam),
        Some(message.lParam),
    );
    true
}
