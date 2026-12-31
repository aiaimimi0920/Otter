//! Win32 input sampling stays here; neither selection model polls the keyboard.
pub use otter_core::capture_selection::{handles, Selection};
use windows::Win32::{
    Foundation::{HWND, POINT, WPARAM},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Verify activation after synchronous callbacks. Don't steal focus if the user switched away.
/// # Safety
/// The selector must be a live window owned by the calling thread.
pub unsafe fn focus_selector(hwnd: HWND) {
    let requested = SetForegroundWindow(hwnd).as_bool();
    if GetForegroundWindow() == hwnd && GetFocus() != hwnd {
        let _ = SetFocus(Some(hwnd));
    }
    if GetForegroundWindow() != hwnd || GetFocus() != hwnd {
        eprintln!("native-selector: keyboard focus unavailable (requested={requested})");
    }
}

pub unsafe fn mouse(model: &mut Selection, point: POINT, flags: WPARAM) {
    model.motion(point, GetKeyState(VK_SPACE.0 as i32) < 0, flags.0 & 4 != 0);
}
pub unsafe fn modifier(
    model: &mut Selection,
    message: u32,
    key: WPARAM,
    point: Option<POINT>,
) -> bool {
    if !model.is_dragging()
        || !matches!(message, WM_KEYDOWN | WM_KEYUP)
        || ![VK_SHIFT.0 as usize, VK_SPACE.0 as usize].contains(&key.0)
    {
        return false;
    }
    let Some(point) = point else { return false };
    let down = |vk: VIRTUAL_KEY| {
        if key.0 == vk.0 as usize {
            message == WM_KEYDOWN
        } else {
            GetKeyState(vk.0 as i32) < 0
        }
    };
    model.motion(point, down(VK_SPACE), down(VK_SHIFT));
    true
}
