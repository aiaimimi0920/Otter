//! Real arrow hit/capture/notification routing; no foreground gate substitution or SendInput.
use super::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

unsafe fn press(f: &Fixture, id: u16) -> (HWND, LPARAM) {
    let child = property(f, id);
    let root = GetAncestor(child, GA_ROOT);
    assert_eq!(Some(root), neuro_mini_ui::property_window(f.panel.0));
    assert_eq!(GetWindow(root, GW_OWNER).unwrap(), f.panel.0);
    let mut r = RECT::default();
    GetClientRect(child, &mut r).unwrap();
    let point = LPARAM(((r.bottom - 4) << 16 | (r.right - 4)) as isize);
    let mut screen = POINT {
        x: r.right - 4,
        y: r.bottom - 4,
    };
    assert!(ClientToScreen(child, &mut screen).as_bool());
    assert_eq!(
        SendMessageW(
            child,
            WM_NCHITTEST,
            None,
            Some(LPARAM(
                ((screen.y as u16 as usize) << 16 | screen.x as u16 as usize) as isize
            ))
        )
        .0,
        HTCLIENT as isize
    );
    let activation = SendMessageW(
        child,
        WM_MOUSEACTIVATE,
        Some(WPARAM(root.0 as usize)),
        Some(LPARAM((WM_LBUTTONDOWN << 16 | HTCLIENT) as isize)),
    );
    assert_eq!(activation.0, MA_ACTIVATE as isize);
    // Emulate only the OS activation consequence on this non-input desktop.
    // It does not activate a window on the user's desktop.
    let _ = SetActiveWindow(root);
    SendMessageW(child, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(point));
    assert_eq!(GetCapture(), child);
    assert_eq!(GetFocus(), child);
    (child, point)
}

#[test]
fn ruler_arrow_mouse_routes_owned_property_root_without_bypassing_foreground() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        f.state.canvas.borrow_mut().ruler.enabled = true;
        refresh(&f.state);
        let before = f.state.canvas.borrow().ruler.list.options();
        // A non-input desktop cannot prove foreground popup acceptance.
        // Assert that limitation, rather than fake it in the production guard.
        assert!(GetForegroundWindow().is_invalid());
        for id in [
            edit_properties::RULER_KIND,
            edit_properties::RULER_VISIBILITY,
        ] {
            let _ = SetActiveWindow(f.owner.0);
            let _ = SetFocus(Some(f.owner.0));
            let (child, point) = press(&f, id);
            SendMessageW(child, WM_LBUTTONUP, None, Some(point));
            assert!(GetCapture().is_invalid());
            let active = GetActiveWindow();
            let focus = GetFocus();
            let mut message = MSG::default();
            assert!(PeekMessageW(
                &mut message,
                Some(f.owner.0),
                tool_panel::EXECUTE,
                tool_panel::EXECUTE,
                PM_REMOVE
            )
            .as_bool());
            assert_eq!(message.wParam.0, usize::from(id));
            assert_eq!(message.lParam.0, neuro_mini_ui::PROPERTY);
            crate::native_menu::cascade::COMPACT_REQUEST.set(None);
            DispatchMessageW(&message);
            assert_eq!(
                crate::native_menu::cascade::COMPACT_REQUEST.take(),
                Some(active),
                "BUTTON activated the property root: do not send its inactive pin as menu owner"
            );
            assert_eq!(GetActiveWindow(), active);
            assert_eq!(GetFocus(), focus);
            assert!(GetCapture().is_invalid() && GetForegroundWindow().is_invalid());
            assert_eq!(f.state.canvas.borrow().ruler.list.options(), before);
            assert!(!f.state.file_dialog.get());
            eprintln!("arrow {id}: HTCLIENT, BUTTON capture/release, PROPERTY notification, matching owner; foreground-null rejected");
        }
    });
}

#[test]
fn ruler_arrow_outside_release_cancels_without_notification_or_preference_change() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        f.state.canvas.borrow_mut().ruler.enabled = true;
        refresh(&f.state);
        let before = f.state.canvas.borrow().ruler.list.options();
        for id in [
            edit_properties::RULER_KIND,
            edit_properties::RULER_VISIBILITY,
        ] {
            let (child, _) = press(&f, id);
            let outside = LPARAM(-1);
            SendMessageW(child, WM_MOUSEMOVE, Some(WPARAM(1)), Some(outside));
            SendMessageW(child, WM_LBUTTONUP, None, Some(outside));
            assert!(GetCapture().is_invalid());
            assert!(neuro_mini_ui::take_property_edit(f.panel.0, id).is_none());
            assert_eq!(f.state.canvas.borrow().ruler.list.options(), before);
            assert!(!f.state.ruler_update_requested.get());
        }
    });
}

#[test]
fn ruler_arrow_queued_click_never_adopts_another_pins_active_window() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let other = Fixture::with_visibility(true);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(other.owner.0, SW_SHOWNOACTIVATE);
        f.state.canvas.borrow_mut().ruler.enabled = true;
        refresh(&f.state);
        let before = f.state.canvas.borrow().ruler.list.options();
        let (child, point) = press(&f, edit_properties::RULER_KIND);
        SendMessageW(child, WM_LBUTTONUP, None, Some(point));
        let _ = SetActiveWindow(other.owner.0);
        let _ = SetFocus(Some(other.owner.0));
        crate::native_menu::cascade::COMPACT_REQUEST.set(None);
        dispatch_property(&f);
        assert_eq!(
            crate::native_menu::cascade::COMPACT_REQUEST.take(),
            Some(f.owner.0)
        );
        assert_eq!(GetActiveWindow(), other.owner.0);
        assert_eq!(GetFocus(), other.owner.0);
        assert!(GetCapture().is_invalid());
        assert_eq!(f.state.canvas.borrow().ruler.list.options(), before);
        assert!(!f.state.ruler_update_requested.get());
    });
}
