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
    unsafe fn pin(visible_panel: bool) -> crate::desktop::document_window::DocumentWindow {
        let instance = crate::desktop::workspace_window_fixture::register();
        let image = crate::desktop::image::Image {
            width: 24,
            height: 20,
            pixels: vec![255; 24 * 20 * 4].into(),
        };
        crate::desktop::document_window::DocumentWindow::create(
            instance,
            State::from_prepared(
                crate::desktop::open_image::PreparedDocument::from_image(image, true).unwrap(),
            )
            .unwrap(),
            visible_panel,
        )
        .unwrap()
    }
    #[test]
    fn idle_strip_routes_lock_to_its_own_pin_but_not_text_or_active_editing() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _sta = crate::desktop::Apartment::new().unwrap();
            let a = pin(true);
            let b = pin(true);
            let owner = a.window.0;
            assert!(windows::Win32::UI::Input::Ime::ImmGetContext(owner).is_invalid());
            let panel = a.panel.0;
            let button = GetDlgItem(Some(panel), 0x6101).unwrap();
            let key = |hwnd, repeat: bool| MSG {
                hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(b'L' as usize),
                lParam: LPARAM((repeat as isize) << 30),
                ..Default::default()
            };
            let route = |s: &State, hwnd, repeat| {
                crate::desktop::tool_panel::translate(s, &key(hwnd, repeat))
            };
            let edit = CreateWindowExW(
                Default::default(),
                windows::core::w!("EDIT"),
                None,
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                40,
                18,
                Some(panel),
                None,
                None,
                None,
            )
            .unwrap();
            let _ = SetFocus(Some(edit));
            assert_eq!(GetFocus(), edit);
            route(&a.state, edit, false);
            assert!(!a.state.pin_locked.get());
            SendMessageW(edit, WM_CHAR, Some(WPARAM(b'l' as usize)), None);
            let mut text = [0; 4];
            assert_eq!(GetWindowTextW(edit, &mut text), 1);
            assert_eq!(text[0], b'l' as u16);
            let _ = SetFocus(Some(button));
            assert_eq!(GetFocus(), button);
            assert!(!route(&b.state, button, false));
            a.state
                .canvas
                .borrow_mut()
                .select_tool(crate::editor::Tool::Line);
            route(&a.state, button, false);
            assert!(!a.state.pin_locked.get());
            a.state
                .canvas
                .borrow_mut()
                .select_tool(crate::editor::Tool::Pan);
            a.state.file_dialog.set(true); // menu's existing nested-loop fence
            route(&a.state, button, false);
            assert!(!a.state.pin_locked.get());
            a.state.file_dialog.set(false);
            crate::desktop::tool_panel::refresh(owner);
            let _ = SetFocus(Some(button)); // focus returns to an enabled control after menu dismissal
            assert_eq!(GetFocus(), button);
            assert!(toggle_available(owner, &a.state));
            let mut class = [0; 64];
            let n = GetClassNameW(button, &mut class);
            assert!(
                String::from_utf16_lossy(&class[..n as usize]).eq_ignore_ascii_case("button"),
                "strip control: {}",
                String::from_utf16_lossy(&class[..n as usize])
            );
            assert_eq!(GetParent(button).unwrap(), panel);
            assert!(route(&a.state, button, false));
            assert!(a.state.pin_locked.get() && !b.state.pin_locked.get());
            assert!(!IsWindowVisible(panel).as_bool());
            let press = |h, repeat| {
                let m = key(h, repeat);
                SendMessageW(h, m.message, Some(m.wParam), Some(m.lParam));
            };
            press(owner, true);
            assert!(a.state.pin_locked.get());
            press(b.window.0, false);
            assert!(a.state.pin_locked.get() && b.state.pin_locked.get());
            let _ = SetFocus(Some(owner));
            assert_eq!(GetFocus(), owner);
            assert!(route(&a.state, owner, false));
            press(owner, true);
            assert!(!a.state.pin_locked.get() && b.state.pin_locked.get());
            crate::desktop::context_menu::execute(b.window.0, &b.state, COMMAND).unwrap();
            assert!(!b.state.pin_locked.get());
        })
    }
    #[test]
    fn pin_lock_message_entry_keeps_window_and_bounds_until_unlocked() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _sta = crate::desktop::Apartment::new().unwrap();
            let doc = pin(false);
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
    #[test]
    fn pin_and_strip_single_l_toggles_once_and_edit_composes_without_locking() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _sta = crate::desktop::Apartment::new().unwrap();
            let doc = pin(true);
            let owner = doc.window.0;
            let panel = doc.panel.0;
            let button = GetDlgItem(Some(panel), 0x6101).unwrap();
            for h in [owner, panel, button] {
                assert!(windows::Win32::UI::Input::Ime::ImmGetContext(h).is_invalid());
            }
            let _ = ShowWindow(owner, SW_SHOW);
            let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            let _ = SetForegroundWindow(owner);
            let step = |hwnd, msg, wp: usize| {
                let mut m = MSG {
                    hwnd,
                    message: msg,
                    wParam: WPARAM(wp),
                    ..Default::default()
                };
                if !crate::desktop::tool_panel::translate(&doc.state, &m) {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&mut m);
                }
                let _ = &mut m;
            };
            // Image focus: one L locks once, one L unlocks once; VK_PROCESSKEY does not toggle.
            let _ = SetFocus(Some(owner));
            step(owner, WM_KEYDOWN, 0xE5); // VK_PROCESSKEY
            assert!(!doc.state.pin_locked.get());
            step(owner, WM_KEYDOWN, b'L' as usize);
            assert!(doc.state.pin_locked.get());
            step(owner, WM_KEYDOWN, b'L' as usize);
            assert!(!doc.state.pin_locked.get());
            // Toolbar button focus: one L locks once, hides strip, returns focus to owner so next L unlocks.
            let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            assert!(IsWindowVisible(panel).as_bool());
            let _ = SetFocus(Some(button));
            assert_eq!(GetFocus(), button);
            step(button, WM_KEYDOWN, 0xE5);
            assert!(!doc.state.pin_locked.get());
            step(button, WM_KEYDOWN, b'L' as usize);
            assert!(doc.state.pin_locked.get());
            assert!(!IsWindowVisible(panel).as_bool());
            assert_eq!(GetFocus(), owner);
            step(owner, WM_KEYDOWN, b'L' as usize);
            assert!(!doc.state.pin_locked.get());
            // Owned EDIT inside property/inline host retains IME context and receives text without toggling lock.
            let edit = CreateWindowExW(
                Default::default(),
                windows::core::w!("EDIT"),
                None,
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                60,
                20,
                Some(panel),
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            assert!(!windows::Win32::UI::Input::Ime::ImmGetContext(edit).is_invalid());
            let _ = SetFocus(Some(edit));
            SendMessageW(edit, WM_IME_STARTCOMPOSITION, None, None);
            step(edit, WM_KEYDOWN, 0xE5);
            step(edit, WM_KEYDOWN, b'L' as usize);
            step(edit, WM_CHAR, b'l' as usize);
            SendMessageW(edit, WM_IME_ENDCOMPOSITION, None, None);
            assert!(!doc.state.pin_locked.get());
            let mut text = [0u16; 8];
            assert_eq!(GetWindowTextW(edit, &mut text), 1);
            assert_eq!(text[0], b'l' as u16);
        })
    }
}
