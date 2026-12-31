//! Overlay-text selection/copy and declared clicks in original pin messages; no separate input windows, hooks, or render layers.
use super::{
    extension_visuals::{Outcome, Views},
    State,
};
use crate::win_prelude::windowsandmessaging::*;
use crate::{editor::Tool, surface_click_event::Modifiers};
use std::rc::Rc;
use windows::core::Result;
#[cfg(test)]
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy)]
pub(super) struct OcrClick {
    pub(super) row: usize,
    screen: POINT,
    time: u32,
}

impl OcrClick {
    pub(super) unsafe fn new(row: usize, screen: POINT) -> Self {
        Self {
            row,
            screen,
            time: GetMessageTime() as u32,
        }
    }

    pub(super) unsafe fn follows(self, first: Self) -> bool {
        self.row == first.row
            && self.time.wrapping_sub(first.time) <= GetDoubleClickTime()
            && self.screen.x.abs_diff(first.screen.x)
                <= (GetSystemMetrics(SM_CXDOUBLECLK) / 2) as u32
            && self.screen.y.abs_diff(first.screen.y)
                <= (GetSystemMetrics(SM_CYDOUBLECLK) / 2) as u32
    }
}

fn allowed(state: &State) -> bool {
    let c = state.canvas.borrow();
    c.pinned
        && c.minified.is_none()
        && !c.crop_mode
        && !c.ruler.enabled
        && !c.blocks_wheel()
        && c.translation
            .as_ref()
            .is_none_or(|layer| layer.editing.is_none())
        && !state.session_end.paused()
        && !state.group_hidden.get()
        && !state.modals.blocked()
        && if unsafe { IsWindowVisible(state.tool_panel.get()).as_bool() } {
            c.tool == Tool::Select && c.selection_enabled
        } else {
            c.tool == Tool::Pan
        }
}
pub(super) fn views(state: &State) -> Option<Rc<Views>> {
    if !allowed(state) || !super::extension_overlay::current(state) {
        return None;
    }
    let c = state.canvas.borrow();
    c.extension_views
        .as_ref()?
        .views(&c, state.resolved_display.borrow().as_ref())
}
fn same(state: &State, old: &Rc<Views>) -> bool {
    views(state).is_some_and(|new| Rc::ptr_eq(old, &new))
}
unsafe fn logical(hwnd: HWND, lp: LPARAM) -> [f32; 2] {
    let factor = 96. / GetDpiForWindow(hwnd).max(96) as f32;
    [
        lp.0 as i16 as f32 * factor,
        (lp.0 >> 16) as i16 as f32 * factor,
    ]
}
pub(super) unsafe fn screen_hit(hwnd: HWND, state: &State, lp: LPARAM) -> bool {
    let mut point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if !ScreenToClient(hwnd, &mut point).as_bool() {
        return false;
    }
    let factor = 96. / GetDpiForWindow(hwnd).max(96) as f32;
    views(state).is_some_and(|v| {
        v.hit([point.x as f32 * factor, point.y as f32 * factor])
            .is_some()
    })
}
unsafe fn refresh(hwnd: HWND, state: &State) -> Result<()> {
    super::extension_visuals::invalidate(hwnd);
    super::pin_window::stationary::refresh(hwnd, state)
}
/// A forwarded press need not have gone through the pin's WM_MOUSEACTIVATE.
/// Never request foreground on a hover, hit-test or hidden document.
unsafe fn focus_text_press(hwnd: HWND, state: &State) -> bool {
    if IsWindowVisible(hwnd).as_bool() {
        if GetForegroundWindow() != hwnd {
            let _ = SetForegroundWindow(hwnd);
            if !state.lifetime.owns(hwnd) {
                return false;
            }
        }
        if GetActiveWindow() != hwnd {
            let _ = SetActiveWindow(hwnd);
            if !state.lifetime.owns(hwnd) {
                return false;
            }
        }
    }
    super::procedure::focus_host(hwnd, state)
}
unsafe fn cancel(hwnd: HWND, state: &State, completed: bool) -> bool {
    let raw = state
        .canvas
        .borrow()
        .extension_views
        .as_ref()
        .map(|b| b.shared());
    let had_selection = completed
        && raw
            .as_ref()
            .is_some_and(|v| v.selected_text().ok().flatten().is_some());
    let captured = raw.is_some_and(|v| v.cancel(completed));
    if captured && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    captured || had_selection
}
unsafe fn modifiers() -> Modifiers {
    let held = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
    Modifiers {
        ctrl_key: held(VK_CONTROL),
        alt_key: held(VK_MENU),
        shift_key: held(VK_SHIFT),
        meta_key: held(VK_LWIN) || held(VK_RWIN),
    }
}
unsafe fn copy_with(
    hwnd: HWND,
    state: &State,
    v: &Rc<Views>,
    text: &str,
    selection: bool,
    publish: impl FnOnce(&str, &dyn Fn() -> bool) -> Result<()>,
) -> Result<()> {
    // Revalidate provenance before copy and after clipboard lock acquisition; hold no model/layout borrow across synchronous Win32 calls.
    let current = || {
        state.lifetime.owns(hwnd)
            && same(state, v)
            && (!selection
                || v.selected_text()
                    .is_ok_and(|selected| selected.as_deref() == Some(text)))
    };
    if current() {
        if let Err(error) = publish(text, &current) {
            eprintln!("native-extension-copy: {error}");
            if current() {
                super::extension_notices::show(
                    hwnd,
                    state,
                    None,
                    crate::ui_text::text("integration-copy-failed"),
                    crate::ui_text::text("integration-copy-retry"),
                )?;
            }
        }
    }
    Ok(())
}
unsafe fn copy(
    hwnd: HWND,
    state: &State,
    v: &Rc<Views>,
    text: &str,
    selection: bool,
) -> Result<()> {
    copy_with(hwnd, state, v, text, selection, |text, current| {
        super::clipboard::copy_extension_text_checked(hwnd, text, current)
    })
}
pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if !matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_LBUTTONUP
            | WM_NCLBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_NCRBUTTONDOWN
            | WM_MOUSEMOVE
            | WM_SETCURSOR
            | WM_KEYDOWN
            | WM_KEYUP
            | WM_CHAR
            | WM_CANCELMODE
            | WM_KILLFOCUS
            | WM_CAPTURECHANGED
            | WM_SHOWWINDOW
            | WM_DESTROY
    ) {
        return None;
    }
    if matches!(msg, WM_RBUTTONDOWN | WM_NCRBUTTONDOWN)
        && super::context_menu::selection::preserve(hwnd, state, lp, msg == WM_NCRBUTTONDOWN)
    {
        return (!focus_text_press(hwnd, state)).then_some(LRESULT(0));
    }
    if matches!(
        msg,
        WM_NCLBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_NCRBUTTONDOWN
            | WM_CANCELMODE
            | WM_KILLFOCUS
            | WM_CAPTURECHANGED
            | WM_DESTROY
    ) || msg == WM_SHOWWINDOW && wp.0 == 0
    {
        let changed = cancel(
            hwnd,
            state,
            matches!(
                msg,
                WM_NCLBUTTONDOWN | WM_RBUTTONDOWN | WM_NCRBUTTONDOWN | WM_DESTROY | WM_SHOWWINDOW
            ),
        );
        if changed {
            if let Err(e) = refresh(hwnd, state) {
                eprintln!("native-extension-selection: {e}");
            }
        }
        return None;
    }
    let v = match views(state) {
        Some(v) => v,
        None => {
            // A popup temporarily blocks input, not the completed selection its command needs.
            cancel(hwnd, state, !state.modals.blocked());
            return None;
        }
    };
    let result = message(hwnd, state, &v, msg, wp, lp);
    match result {
        Ok(true) => Some(LRESULT(if msg == WM_SETCURSOR { 1 } else { 0 })),
        Ok(false) => None,
        Err(e) => {
            eprintln!("native-extension-input: {e}");
            cancel(hwnd, state, true);
            Some(LRESULT(0))
        }
    }
}
unsafe fn message(
    hwnd: HWND,
    state: &State,
    v: &Rc<Views>,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Result<bool> {
    let point = logical(hwnd, lp);
    match msg {
        WM_KEYDOWN | WM_KEYUP | WM_CHAR => {
            let mods = modifiers();
            if mods.ctrl_key
                && !mods.alt_key
                && !mods.meta_key
                && matches!((msg, wp.0), (WM_KEYDOWN | WM_KEYUP, 0x43) | (WM_CHAR, 3))
                && GetFocus() == hwnd
            {
                if let Some(text) = v.selected_text()? {
                    if msg == WM_KEYDOWN && lp.0 & (1 << 30) == 0 {
                        copy(hwnd, state, v, &text, true)?;
                    }
                    return Ok(true);
                }
            }
            if msg == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize {
                cancel(hwnd, state, true);
                refresh(hwnd, state)?;
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            // Focus changes can synchronously retire the host or replace the overlay.
            // Acquire focus before beginning selection so reentrant cancellation cannot erase it.
            if let Some(hit) = v.hit(point) {
                let alive = if hit.text {
                    focus_text_press(hwnd, state)
                } else {
                    super::procedure::focus_host(hwnd, state)
                };
                if !alive || !same(state, v) {
                    return Ok(true);
                }
            }
            if v.begin(point, msg == WM_LBUTTONDBLCLK)? {
                SetCapture(hwnd);
                if GetCapture() != hwnd || !same(state, v) {
                    cancel(hwnd, state, true);
                }
                refresh(hwnd, state)?;
                return Ok(true);
            }
            refresh(hwnd, state)?;
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if v.dragging() => {
            if GetCapture() != hwnd {
                cancel(hwnd, state, false);
                return Ok(true);
            }
            if msg == WM_MOUSEMOVE {
                if !v.update(point)? {
                    return Ok(true);
                }
                // The parked zoom proxy owns the visible frame. Invalidating
                // the masked host as well rebuilds that same frame twice.
                if super::pin_window::stationary::active(state) {
                    if let Err(error) = super::pin_window::stationary::refresh(hwnd, state) {
                        super::extension_visuals::invalidate(hwnd);
                        return Err(error);
                    }
                    return Ok(true);
                }
            } else {
                let outcome = v.finish(point, modifiers())?;
                // End completed-selection gestures before releasing capture; WM_CAPTURECHANGED must not clear completed ranges.
                let _ = ReleaseCapture();
                if same(state, v) {
                    match outcome {
                        Outcome::Edit(row) => {
                            super::translation_gesture::edit_ocr_row(hwnd, state, lp, row)?;
                        }
                        Outcome::Selected => {
                            if state.interaction_extras.get().auto_copy_ocr_selection {
                                super::context_menu::selection::copy_selection(hwnd, state, v)?;
                            }
                        }
                        Outcome::Copy(text) => copy(hwnd, state, v, &text, false)?,
                        Outcome::Command { command, input } => {
                            super::extension_commands::request_input(hwnd, state, &command, input)?
                        }
                        Outcome::None => (),
                    }
                }
            }
            refresh(hwnd, state)?;
            return Ok(true);
        }
        WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 => {
            let mut p = POINT::default();
            if GetCursorPos(&mut p).is_ok() && ScreenToClient(hwnd, &mut p).as_bool() {
                let factor = 96. / GetDpiForWindow(hwnd).max(96) as f32;
                if let Some(hit) = v.hit([p.x as f32 * factor, p.y as f32 * factor]) {
                    SetCursor(Some(LoadCursorW(
                        None,
                        if v.ocr_run(&hit) { IDC_IBEAM } else { IDC_HAND },
                    )?));
                    return Ok(true);
                }
            }
        }
        _ => (),
    }
    Ok(false)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "extension_input_tests.rs"]
mod tests;
