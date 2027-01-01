//! Pin-only edit strip. Resident and non-pinned documents own no auxiliary HWND.
use super::{tool_panel_availability::Availability, State, Window};
use crate::win_prelude::windowsandmessaging::*;
pub(super) use otter_desktop_kit::tool_panel_font as font;
use windows::core::Result;
#[cfg(test)]
use windows::Win32::Foundation::{GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[cfg(test)]
use windows::{core::w, Win32::System::LibraryLoader::GetModuleHandleW};
#[path = "tool_panel_keyboard.rs"]
mod keyboard;
#[path = "edit_strip_popup.rs"]
pub(super) mod popup;
#[path = "tool_panel_position.rs"]
pub(super) mod position;
#[path = "edit_strip.rs"]
pub(in crate::desktop) mod strip;
#[cfg(test)]
pub(super) use strip::icons_for_test;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(super) use strip::smoke as pinned_smoke;
pub(super) use strip::{follow, moving_positions};
pub(super) const EXECUTE: u32 = WM_APP + 90;

pub(super) unsafe fn translate(state: &State, message: &MSG) -> bool {
    if state.click.active() {
        return false;
    }
    if ruler_key(state, message) {
        return true;
    }
    if super::pin_settings::translate(state, message) {
        return true;
    }
    if keyboard::translate_property(state, message) {
        return true;
    }
    if state.lifetime.owns(message.hwnd)
        && message.message == WM_KEYDOWN
        && message.wParam.0 == b'L' as usize
    {
        return keyboard::translate(state, message);
    }
    let Some(owner) = keyboard::owner(state) else {
        return false;
    };
    let panel = state.tool_panel.get();
    if !IsWindow(Some(panel)).as_bool()
        || !(message.hwnd == panel || IsChild(panel, message.hwnd).as_bool())
    {
        return false;
    }
    refresh(owner);
    if keyboard::translate(state, message) {
        return true;
    }
    if neuro_mini_ui::is_toolbar(panel)
        && super::edit_mode::shortcut(
            owner,
            state,
            message.message,
            message.wParam.0,
            message.lParam.0 & (1 << 30) != 0,
        )
    {
        return true;
    }
    IsDialogMessageW(panel, message).as_bool()
}

/// Reserve this pin-local system key before extension accelerators or dialog
/// mnemonic translation. Never proxy text fields or another pin's focus.
pub(super) unsafe fn ruler_key(state: &State, m: &MSG) -> bool {
    // Some local translations deliver a regular key message with Alt still
    // down on this queue. Never claim plain R, AltGr or another field's key.
    if !(m.message == WM_SYSKEYDOWN
        || (m.message == WM_KEYDOWN && GetKeyState(VK_MENU.0 as i32) < 0))
        || m.wParam.0 != b'R' as usize
        || [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
            .iter()
            .any(|k| GetKeyState(k.0 as i32) < 0)
        || !(GetFocus() == m.hwnd
            || (GetFocus().is_invalid()
                && GetActiveWindow() == m.hwnd
                && state.lifetime.owns(m.hwnd)))
        || state.click.active()
        || state.session_end.paused()
        || state.modals.blocked()
        || state.group_hidden.get()
        || state.pin_locked.get()
        || state.group_locked.get()
        || state.inline_text.borrow().is_some()
    {
        return false;
    }
    let panel = state.tool_panel.get();
    let host = if state.lifetime.owns(m.hwnd) {
        m.hwnd
    } else {
        let Some(host) = keyboard::owner(state) else {
            return false;
        };
        let prop = neuro_mini_ui::property_window(panel);
        let parent = GetParent(m.hwnd).ok();
        let mut class = [0; 16];
        let button = GetClassNameW(m.hwnd, &mut class) == 6
            && String::from_utf16_lossy(&class[..6]).eq_ignore_ascii_case("button");
        if !neuro_mini_ui::is_toolbar(panel)
            || !(m.hwnd == panel
                || prop == Some(m.hwnd)
                || (button
                    && (parent == Some(panel) || neuro_mini_ui::property_contains(panel, m.hwnd))))
            || !keyboard::available(state)
        {
            return false;
        }
        host
    };
    if m.message == WM_KEYDOWN {
        super::pixel_ruler_hud::toggle_key(host, state, m.lParam)
    } else {
        super::pixel_ruler_hud::shortcut(host, state, m.wParam, m.lParam)
    }
}

pub(super) unsafe fn create(owner: HWND, state: &State, visible: bool) -> Result<Window> {
    if !state.canvas.borrow().pinned {
        return Ok(Window(HWND::default()));
    }
    strip::create(owner, state, visible)
}
pub(super) unsafe fn prepare(panel: HWND, state: &State) -> Result<()> {
    if panel.is_invalid() && !state.canvas.borrow().pinned {
        return Ok(());
    }
    neuro_mini_ui::prepare(panel)?;
    strip::detach_ime(panel);
    strip::refresh(state);
    Ok(())
}
pub(super) unsafe fn refresh_language(state: &State) {
    let panel = state.tool_panel.get();
    if !IsWindow(Some(panel)).as_bool() {
        return;
    }
    let title = "edit-strip-title";
    let _ = SetWindowTextW(
        panel,
        &windows::core::HSTRING::from(crate::ui_text::text(title)),
    );
    invalidate(state);
}
pub(super) unsafe fn invalidate(state: &State) {
    if neuro_mini_ui::is_toolbar(state.tool_panel.get()) {
        strip::refresh(state);
    }
}
// Compare after command/timer processing, not before, so the last asynchronous delivery immediately reaches the panel too.
pub(super) unsafe fn refresh(owner: HWND) {
    if !IsWindow(Some(owner)).as_bool() {
        return;
    }
    let pointer = GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State;
    if pointer.is_null() {
        return;
    }
    let state = &*pointer;
    invalidate(state);
}
pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if let Some(result) = keyboard::dispatch(hwnd, state, msg, wp, lp) {
        return Some(result);
    }
    if msg == EXECUTE {
        if neuro_mini_ui::is_toolbar(state.tool_panel.get()) {
            if lp.0 == neuro_mini_ui::PANEL {
                if let Err(e) = super::pin_settings::execute(hwnd, state, wp.0 as u16) {
                    eprintln!("native-pin-settings: {e}");
                }
            } else if lp.0 == neuro_mini_ui::PANEL_CLOSE {
                super::pin_settings::close(state);
            } else if lp.0 == neuro_mini_ui::PROPERTY {
                if let Err(e) = super::edit_properties::execute(hwnd, state, wp.0 as u16) {
                    eprintln!("native-edit-properties: {e}");
                }
            } else if matches!(
                lp.0,
                super::edit_properties::presets::MENU | super::edit_properties::presets::OVERWRITE
            ) {
                if let Err(e) =
                    super::edit_properties::presets::gesture(hwnd, state, HWND(wp.0 as _), lp.0)
                {
                    eprintln!("native-style-preset-gesture: {e}");
                }
            } else if wp.0 == 0 && lp.0 == neuro_mini_ui::PREPARED {
                strip::refresh(state);
            } else if wp.0 == 0 && lp.0 == neuro_mini_ui::CLOSE {
                strip::close(hwnd, state);
            } else {
                strip::execute(hwnd, state, wp.0, lp.0 == 1);
            }
        }
        return Some(LRESULT(0));
    }
    None
}
