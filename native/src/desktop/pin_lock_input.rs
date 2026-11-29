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
    brush.SetColor(&D2D1_COLOR_F {
        r: 0.88,
        g: 0.80,
        b: 0.45,
        a: 0.95,
    });
    for x in [2., size.width - 10.] {
        for y in [2., size.height - 12.] {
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
pub(in crate::desktop) unsafe fn toggle(hwnd: HWND, state: &State) {
    let Some(next) = locks(state).toggled_pin() else {
        return;
    };
    if state.file_dialog.get()
        || state.modals.blocked()
        || super::editing_busy(state)
        || !state.canvas.borrow().pinned
        || GetCapture() == hwnd
    {
        return;
    }
    if !state.pin_locked.get() && IsWindowVisible(state.tool_panel.get()).as_bool() {
        return;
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
        && !state.file_dialog.get()
        && !state.modals.blocked()
        && state.inline_text.borrow().is_none()
        && state.canvas.borrow().pinned
        && !IsWindowVisible(state.tool_panel.get()).as_bool()
    {
        if lp.0 & (1 << 30) == 0 {
            toggle(hwnd, state)
        }
        return Some(LRESULT(0));
    }
    if !state.pin_locked.get() {
        return None;
    }
    use otter_core::pin_lock_policy::Intent;
    let intent = match msg {
        WM_NCHITTEST if !state.click.active() => return Some(LRESULT(HTCLIENT as isize)),
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_NCLBUTTONDOWN
        | WM_NCLBUTTONDBLCLK | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Intent::Manipulate,
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Intent::Escape,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_lock_message_entry_keeps_window_and_bounds_until_unlocked() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _sta = crate::desktop::Apartment::new().unwrap();
            let instance = crate::desktop::workspace_window_fixture::register();
            let image = crate::desktop::image::Image {
                width: 24,
                height: 20,
                pixels: vec![255; 24 * 20 * 4].into(),
            };
            let doc = crate::desktop::document_window::DocumentWindow::create(
                instance,
                State::from_prepared(
                    crate::desktop::open_image::PreparedDocument::from_image(image, true).unwrap(),
                )
                .unwrap(),
                false,
            )
            .unwrap();
            let h = doc.window.0;
            let rect = || {
                let mut r = RECT::default();
                GetWindowRect(h, &mut r).unwrap();
                r
            };
            let before = rect();
            SendMessageW(h, WM_KEYDOWN, Some(WPARAM(b'L' as usize)), None);
            assert!(doc.state.pin_locked.get());
            for msg in [WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_LBUTTONUP, WM_MOUSEWHEEL] {
                SendMessageW(h, msg, Some(WPARAM(8)), Some(LPARAM(10 | 10 << 16)));
            }
            SendMessageW(h, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
            assert!(IsWindow(Some(h)).as_bool());
            assert_eq!(before, rect());
            for msg in [WM_CONTEXTMENU, WM_CLOSE, WM_SYSKEYDOWN] {
                assert!(dispatch(h, &doc.state, msg, WPARAM(0), LPARAM(0)).is_none());
            }
            crate::desktop::context_menu::execute(h, &doc.state, COMMAND).unwrap();
            assert!(!doc.state.pin_locked.get());
            assert!(dispatch(h, &doc.state, WM_LBUTTONDOWN, WPARAM(0), LPARAM(0)).is_none());
        })
    }
}
