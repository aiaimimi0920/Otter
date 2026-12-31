//! Presentation-only pixel toggles. Window ownership and settled-edit admission stay intact.
use super::{pin_settings, State};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, MSG, WM_SYSKEYDOWN};

fn key(code: usize, alt: bool, ctrl: bool, shift: bool) -> Option<u16> {
    match (code, alt, ctrl, shift) {
        (0x4e, true, false, false) => Some(pin_settings::PIXEL_CRISP),
        (0x47, true, false, false) => Some(pin_settings::PIXEL_GRID),
        _ => None,
    }
}
pub(super) unsafe fn toggle(hwnd: HWND, state: &State, id: u16) {
    if !pin_settings::ready(state) || state.pin_locked.get() {
        return;
    }
    // Return a parked resize proxy before changing the visible pixel contract.
    super::pin_window::animation::stop(hwnd, state);
    if super::pin_window::preview::active(state) {
        return;
    }
    let mut view = state.pixel_view.get();
    match id {
        pin_settings::PIXEL_CRISP => view.toggle_crisp(),
        pin_settings::PIXEL_GRID => view.toggle_grid(),
        _ => return,
    }
    state.pixel_view.set(view);
    state.canvas.borrow_mut().pixel_view = view;
    super::tool_panel::refresh(hwnd);
    let _ = InvalidateRect(Some(hwnd), None, false);
}
pub(super) unsafe fn shortcut(hwnd: HWND, state: &State, wp: WPARAM, lp: LPARAM) -> bool {
    let alt = lp.0 & (1 << 29) != 0
        || GetFocus().is_invalid()
            && GetActiveWindow() == hwnd
            && GetKeyState(VK_MENU.0 as i32) < 0;
    let Some(id) = key(
        wp.0,
        alt,
        GetKeyState(VK_CONTROL.0 as i32) < 0,
        GetKeyState(VK_SHIFT.0 as i32) < 0,
    ) else {
        return false;
    };
    if !state.canvas.borrow().pinned {
        return false;
    }
    if lp.0 & (1 << 30) == 0 {
        toggle(hwnd, state, id);
    }
    true
}
pub(super) unsafe fn translate(hwnd: HWND, message: &MSG) -> bool {
    if message.message != WM_SYSKEYDOWN || super::clipboard_input::is_edit_control(message.hwnd) {
        return false;
    }
    if key(
        message.wParam.0,
        true,
        GetKeyState(VK_CONTROL.0 as i32) < 0,
        GetKeyState(VK_SHIFT.0 as i32) < 0,
    )
    .is_none()
    {
        return false;
    }
    SendMessageW(
        hwnd,
        message.message,
        Some(message.wParam),
        Some(message.lParam),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::pin_pixel_view::PixelViewConfig;
    #[test]
    fn pin_settings_pixel_shortcuts_require_exact_modifiers() {
        for (code, expected) in [
            (0x4e, Some(pin_settings::PIXEL_CRISP)),
            (0x47, Some(pin_settings::PIXEL_GRID)),
            (0x52, None),
            (0x43, None),
        ] {
            assert_eq!(key(code, true, false, false), expected);
            for (alt, ctrl, shift) in [
                (false, false, false),
                (true, true, false),
                (true, false, true),
                (false, true, true),
            ] {
                assert_eq!(key(code, alt, ctrl, shift), None);
            }
        }
    }
    #[test]
    fn pin_settings_pixel_shortcut_sequence_preserves_linked_state() {
        let mut view = PixelViewConfig::default();
        for (code, expected) in [
            (0x47, (true, true)),
            (0x4e, (false, false)),
            (0x4e, (true, false)),
            (0x47, (true, true)),
            (0x47, (true, false)),
        ] {
            match key(code, true, false, false).unwrap() {
                pin_settings::PIXEL_CRISP => view.toggle_crisp(),
                pin_settings::PIXEL_GRID => view.toggle_grid(),
                _ => unreachable!(),
            }
            assert_eq!((view.crisp_upscale, view.show_grid), expected);
        }
    }
}
