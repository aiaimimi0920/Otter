//! Exercise the real key-to-dialog path without touching the user's input desktop.
use super::super::{
    document_window::DocumentWindow, extension_overlay, image::Image, loom_mcp_push_options,
    open_image::PreparedDocument, pin_egress_dialog, pin_print_options, tool_panel,
    workspace_window_fixture, Apartment,
};
use super::*;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
    },
};

thread_local! {
    static OWNER: Cell<HWND> = Cell::new(HWND::default());
    static FIELD: Cell<u16> = const { Cell::new(0) };
    static OPENED: Cell<bool> = const { Cell::new(false) };
    static CLOSED: Cell<bool> = const { Cell::new(false) };
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

unsafe extern "system" fn close_dialog(hwnd: HWND, _: LPARAM) -> BOOL {
    if GetWindow(hwnd, GW_OWNER).ok() != Some(OWNER.get())
        || GetDlgItem(Some(hwnd), pin_egress_dialog::ACCEPT.into()).is_err()
    {
        return true.into();
    }
    let visible =
        IsWindowVisible(hwnd).as_bool() && GetDlgItem(Some(hwnd), FIELD.get().into()).is_ok();
    if visible || DEADLINE.get().is_some_and(|end| Instant::now() >= end) {
        OPENED.set(visible);
        CLOSED.set(true);
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        return false.into();
    }
    true.into()
}

unsafe extern "system" fn inspect_dialog(_: HWND, _: u32, timer: usize, _: u32) {
    let _ = EnumThreadWindows(GetCurrentThreadId(), Some(close_dialog), LPARAM(0));
    if CLOSED.get() {
        let _ = KillTimer(None, timer);
    }
}

fn pin_dialog(key: VIRTUAL_KEY, shift: bool, field: u16, from_button: bool) {
    workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut prepared = PreparedDocument::from_image(
            Image {
                width: 64,
                height: 32,
                pixels: vec![255; 64 * 32 * 4].into(),
            },
            true,
        )
        .unwrap();
        prepared.record_history = true;
        let metadata =
            crate::capture_job::Context::region(None, 64, 32, "gdi").metadata(false, false);
        prepared.capture_source =
            Some(super::super::canvas::CaptureSource::from_session(&metadata.to_string()).unwrap());
        let state = State::from_prepared(prepared).unwrap();
        let doc =
            DocumentWindow::create(workspace_window_fixture::register(), state, false).unwrap();
        let hwnd = doc.window.0;
        let _ = ShowWindow(hwnd, SW_SHOW);
        extension_overlay::sync(hwnd, &doc.state).unwrap();
        assert!(doc
            .state
            .canvas
            .borrow()
            .extension_views
            .as_ref()
            .is_some_and(|bound| bound.is_empty()));
        let focus = if from_button {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_F4.0 as usize)), None);
            let panel = doc.state.tool_panel.get();
            assert!(IsWindowVisible(panel).as_bool());
            GetDlgItem(Some(panel), 0x6101).unwrap()
        } else {
            hwnd
        };
        let _ = SetFocus(Some(focus));
        assert_eq!(GetFocus(), focus);
        OWNER.set(hwnd);
        FIELD.set(field);
        OPENED.set(false);
        CLOSED.set(false);
        DEADLINE.set(Some(Instant::now() + Duration::from_secs(2)));
        let timer = SetTimer(None, 0, 10, Some(inspect_dialog));
        assert_ne!(timer, 0);
        let mut keys = [0; 256];
        keys[VK_CONTROL.0 as usize] = 0x80;
        keys[VK_SHIFT.0 as usize] = if shift { 0x80 } else { 0 };
        SetKeyboardState(&keys).unwrap();
        assert!(GetKeyState(VK_CONTROL.0.into()) < 0, "test Ctrl state");
        assert_eq!(GetKeyState(VK_SHIFT.0.into()) < 0, shift);
        let msg = MSG {
            hwnd: focus,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            lParam: LPARAM(1),
            ..Default::default()
        };
        let dispatch = || {
            if !tool_panel::translate(&doc.state, &msg) {
                DispatchMessageW(&msg);
            }
        };
        if shift {
            use crate::shortcut_policy::{Chord, CTRL, SHIFT};
            dispatch();
            assert!(!doc.state.loom_mcp_worker.requested());
            doc.state.shortcut_policy.borrow_mut().set_chord(
                "pin.copy-mcp",
                Some(Chord {
                    key: b'L',
                    modifiers: CTRL | SHIFT,
                }),
            );
        }
        dispatch();
        let _ = KillTimer(None, timer);
        if shift {
            assert!(!OPENED.get());
            assert!(doc.state.loom_mcp_worker.requested());
        } else {
            assert!(OPENED.get(), "shortcut did not open its visible dialog");
        }
        let menu = super::super::context_menu::build(&doc.state).unwrap();
        let tree = crate::native_menu::snapshot(menu.0).unwrap();
        let (menu_label, command, hint) = if shift {
            ("pin-context-more-copy", PUSH, "\tCtrl+Shift+L")
        } else {
            ("pin-context-more-save", PRINT, "\tCtrl+P")
        };
        let sub = tree
            .iter()
            .find(|item| item.label == crate::ui_text::text(menu_label))
            .and_then(|item| item.children.as_ref())
            .expect("shortcut submenu");
        assert!(sub
            .iter()
            .any(|i| i.command == command && i.label.ends_with(hint)));
        assert!(
            !doc.state.file_dialog.get(),
            "dialog guard was not released"
        );
    });
}

#[test]
fn pin_egress_shortcut_opens_visible_print_preview() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        pin_egress_dialog::fixture::print_pair();
    });
    for from_button in [false, true] {
        pin_dialog(VK_P, false, pin_print_options::PRINTER, from_button);
    }
}

#[test]
fn pin_egress_shortcut_queues_pointer_without_dialog() {
    for from_button in [false, true] {
        pin_dialog(VK_L, true, loom_mcp_push_options::NODE, from_button);
    }
}
