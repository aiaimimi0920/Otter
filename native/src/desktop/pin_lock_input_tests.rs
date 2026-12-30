//! Owned pin windows: lock gesture, display badge and text input.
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
        let route =
            |s: &State, hwnd, repeat| crate::desktop::tool_panel::translate(s, &key(hwnd, repeat));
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
        doc.state.canvas.borrow_mut().software_renderer = true;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let paint_corner = || {
            let _ = InvalidateRect(Some(h), None, false);
            SendMessageW(h, WM_PAINT, None, None);
            doc.state
                .canvas
                .borrow()
                .ruler_strip(crate::desktop::ruler_surface::Strip {
                    x: 4,
                    y: 9,
                    w: 1,
                    h: 1,
                })
                .unwrap()
                .pixels
                .to_vec()
        };
        let png = || {
            let c = doc.state.canvas.borrow();
            crate::desktop::export::style::Snapshot::default()
                .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
                .unwrap()
        };
        let unlocked = paint_corner();
        let original = png();
        let rect = || {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).unwrap();
            r
        };
        let before = rect();
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(b'L' as usize)), None);
        assert!(doc.state.pin_locked.get());
        assert_ne!(paint_corner(), unlocked);
        assert_eq!(png().as_ref(), original.as_ref());
        for msg in [WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_LBUTTONUP] {
            SendMessageW(h, msg, Some(WPARAM(8)), Some(LPARAM(10 | 10 << 16)));
        }
        let wheel = || {
            use windows::Win32::System::SystemServices::MK_CONTROL;
            let mut original_keys = [0; 256];
            GetKeyboardState(&mut original_keys).unwrap();
            let mut control = [0; 256];
            control[VK_CONTROL.0 as usize] = 0x80;
            SetKeyboardState(&control).unwrap();
            SendMessageW(
                h,
                WM_MOUSEWHEEL,
                Some(WPARAM((120 << 16) | MK_CONTROL.0 as usize)),
                Some(LPARAM(
                    (before.left as u16 as isize) | ((before.top as u16 as isize) << 16),
                )),
            );
            SetKeyboardState(&original_keys).unwrap();
        };
        wheel();
        assert_eq!(before, rect());
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(VK_DELETE.0 as usize)), None);
        assert!(IsWindow(Some(h)).as_bool());
        assert_eq!(before, rect());
        for msg in [WM_CONTEXTMENU, WM_CLOSE, WM_SYSKEYDOWN] {
            assert!(dispatch(h, &doc.state, msg, WPARAM(0), LPARAM(0)).is_none());
        }
        crate::desktop::context_menu::execute(h, &doc.state, COMMAND).unwrap();
        assert!(!doc.state.pin_locked.get());
        assert_eq!(paint_corner(), unlocked);
        assert!(dispatch(h, &doc.state, WM_LBUTTONDOWN, WPARAM(0), LPARAM(0)).is_none());
        wheel();
        assert!((rect().right - rect().left) > before.right - before.left);
    })
}
#[test]
fn pin_and_strip_single_l_toggles_once_and_edit_composes_without_locking() {
    use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext};

    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _sta = crate::desktop::Apartment::new().unwrap();
        let doc = pin(true);
        let owner = doc.window.0;
        let panel = doc.panel.0;
        let button = GetDlgItem(Some(panel), 0x6101).unwrap();
        for h in [owner, panel, button] {
            assert!(ImmGetContext(h).is_invalid());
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
        // An owned EDIT retains IME context and receives text without toggling lock.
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
        let context = ImmGetContext(edit);
        assert!(!context.is_invalid());
        assert!(ImmReleaseContext(edit, context).as_bool());
        let _ = SetFocus(Some(edit));
        assert_eq!(GetFocus(), edit);
        SendMessageW(edit, WM_IME_STARTCOMPOSITION, None, None);
        step(edit, WM_KEYDOWN, 0xE5);
        step(edit, WM_KEYDOWN, b'L' as usize);
        step(edit, WM_CHAR, b'l' as usize);
        SendMessageW(edit, WM_IME_ENDCOMPOSITION, None, None);
        assert!(!doc.state.pin_locked.get());
        let mut text = [0u16; 8];
        assert_eq!(GetWindowTextW(edit, &mut text), 1);
        assert_eq!(text[0], b'l' as u16);
        drop(doc);
        for hwnd in [edit, button, panel, owner] {
            assert!(!IsWindow(Some(hwnd)).as_bool(), "leaked Pin HWND: {hwnd:?}");
        }
    })
}
