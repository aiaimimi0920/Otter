//! The per-pin lock blocks accidental geometry/edit gestures. It is neither a
//! group permission nor click-through: the pin keeps its context menu and copy.
use super::*;
use windows::Win32::Graphics::Gdi::InvalidateRect;
pub(in crate::desktop) const COMMAND: usize = 0x21ce;
/// Display-only chrome, drawn after redaction and the lens pass; never used by export.
pub(in crate::desktop) unsafe fn marks(
    target: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
    let size = target.GetSize();
    if size.width < 20. || size.height < 20. {
        return;
    }
    let before = brush.GetColor();
    for x in [2., size.width - 10.] {
        for y in [2., size.height - 12.] {
            brush.SetColor(&D2D1_COLOR_F {
                r: 0.08,
                g: 0.08,
                b: 0.08,
                a: 1.,
            });
            target.FillRectangle(
                &D2D_RECT_F {
                    left: x - 2.,
                    top: y - 2.,
                    right: x + 10.,
                    bottom: y + 12.,
                },
                brush,
            );
            brush.SetColor(&D2D1_COLOR_F {
                r: 1.,
                g: 0.86,
                b: 0.36,
                a: 1.,
            });
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: x + 2.,
                    top: y + 1.,
                    right: x + 6.,
                    bottom: y + 6.,
                },
                brush,
                1.5,
                None,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top: y + 5.,
                    right: x + 8.,
                    bottom: y + 10.,
                },
                brush,
            );
        }
    }
    brush.SetColor(&before);
}
pub(in crate::desktop) fn locks(state: &State) -> otter_core::pin_lock_policy::Locks {
    otter_core::pin_lock_policy::Locks {
        pin: state.pin_locked.get(),
        group: state.group_locked.get(),
        pass_through: state.click.active(),
    }
}
unsafe fn toggle_available(hwnd: HWND, state: &State) -> bool {
    !state.file_dialog.get()
        && !state.modals.blocked()
        && !state.session_end.paused()
        && !super::editing_busy(state)
        && state.canvas.borrow().pinned
        && GetCapture() != hwnd
        && !crate::desktop::tool_panel::popup::active(state)
        && !crate::desktop::pin_click_through::drafting(state)
        && (!IsWindowVisible(state.tool_panel.get()).as_bool()
            || state.pin_locked.get()
            || state.canvas.borrow().pin_move_ready())
}
pub(in crate::desktop) unsafe fn toggle(hwnd: HWND, state: &State) {
    let Some(next) = locks(state).toggled_pin() else {
        return;
    };
    if !toggle_available(hwnd, state) {
        return;
    }
    let panel = state.tool_panel.get();
    if next && IsWindowVisible(panel).as_bool() {
        // Retire the idle edit strip before locking, so its commands cannot edit a locked pin.
        if let Err(error) = crate::desktop::edit_mode::toolbar_mode(hwnd, state, false) {
            eprintln!("native-pin-lock-strip: {error}");
            return;
        }
        let focus = GetFocus();
        let active = GetActiveWindow();
        let restore_focus = (focus == panel || IsChild(panel, focus).as_bool())
            && (active == panel || active == hwnd);
        let _ = ShowWindow(panel, SW_HIDE);
        crate::desktop::pin_ai_spatial::follow(hwnd, state);
        if restore_focus {
            if GetActiveWindow() != hwnd {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow(hwnd);
            }
            let _ = SetFocus(Some(hwnd));
        }
    }
    state.pin_locked.set(next);
    let _ = InvalidateRect(Some(hwnd), None, false);
}
pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if msg == WM_KEYDOWN
        && wp.0 == b'L' as usize
        && GetKeyState(VK_CONTROL.0 as i32) >= 0
        && GetKeyState(VK_SHIFT.0 as i32) >= 0
        && GetKeyState(VK_MENU.0 as i32) >= 0
        && GetKeyState(VK_LWIN.0 as i32) >= 0
        && GetKeyState(VK_RWIN.0 as i32) >= 0
        && toggle_available(hwnd, state)
    {
        if lp.0 & (1 << 30) == 0 {
            toggle(hwnd, state)
        }
        return Some(LRESULT(0));
    }
    if !state.pin_locked.get() {
        return None;
    }
    if msg == WM_LBUTTONDOWN && GetActiveWindow() == hwnd && state.inline_text.borrow().is_none() {
        // A locked pin consumes the click before the usual canvas focus path.
        let _ = SetFocus(Some(hwnd));
    }
    use otter_core::pin_lock_policy::Intent;
    let intent = match msg {
        WM_NCHITTEST if !state.click.active() => return Some(LRESULT(HTCLIENT as isize)),
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_NCLBUTTONDOWN
        | WM_NCLBUTTONDBLCLK | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Intent::Manipulate,
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize || wp.0 == VK_DELETE.0 as usize => {
            Intent::Escape
        }
        WM_KEYDOWN if wp.0 == b'E' as usize && GetKeyState(VK_CONTROL.0 as i32) < 0 => {
            Intent::ToggleEditor
        }
        WM_KEYDOWN if wp.0 == b'C' as usize => Intent::Copy,
        WM_SYSKEYDOWN if matches!(wp.0, 0x34 | 0x35) => Intent::ViewSavedResult,
        WM_CONTEXTMENU => Intent::ContextMenu,
        WM_CLOSE => Intent::CloseWindow,
        WM_SYSCOMMAND if matches!(wp.0 as u32 & 0xfff0, SC_MOVE | SC_SIZE) => Intent::Manipulate,
        _ => Intent::Other,
    };
    locks(state).intercepts(intent).then_some(LRESULT(0))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_lock_input_tests.rs"]
mod tests;
