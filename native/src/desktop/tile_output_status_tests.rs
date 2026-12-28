//! Owned short-status-window closure and synchronous reentrancy; no user-focus stealing, hooks, or input injection.
use super::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, SUBCLASSPROC};

thread_local! {
    static TEXT_ATTEMPTS: Cell<u32> = const { Cell::new(0) };
}

// Keep the live-theme lifetime subclass in the chain during reentrant destruction.
unsafe extern "system" fn fail_first_text(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_SETTEXT
        && TEXT_ATTEMPTS.with(|count| {
            let previous = count.get();
            count.set(previous + 1);
            previous == 0
        })
    {
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe extern "system" fn close_on_text(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_SETTEXT {
        let _ = DestroyWindow(hwnd);
        LRESULT(1)
    } else {
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
unsafe extern "system" fn close_on_show(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_SHOWWINDOW && wp.0 != 0 {
        let _ = DestroyWindow(hwnd);
        LRESULT(0)
    } else {
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[test]
fn status_button_and_close_are_terminal_and_do_not_post_process_quit() {
    unsafe {
        for (message, command) in [(WM_COMMAND, 1), (WM_CLOSE, 0)] {
            let window = StatusWindow::new().unwrap();
            assert!(!window.stopped());
            window.show("Otter Tile · 等待显示器");
            assert!(IsWindowVisible(window.hwnd).as_bool());
            SendMessageW(window.hwnd, message, Some(WPARAM(command)), Some(LPARAM(0)));
            assert!(window.stopped());
            assert!(!IsWindow(Some(window.hwnd)).as_bool());
            window.show("Otter Tile · 正在回收输出");
            window.hide();
            assert!(window.stopped());
        }
        let mut message = MSG::default();
        assert!(!PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_NOREMOVE).as_bool());
    }
}

#[test]
fn status_text_and_show_reentrant_close_never_reuse_destroyed_window() {
    unsafe {
        let callbacks: [SUBCLASSPROC; 2] = [Some(close_on_text), Some(close_on_show)];
        for procedure in callbacks {
            let window = StatusWindow::new().unwrap();
            SetWindowSubclass(window.hwnd, procedure, 2, 0)
                .ok()
                .unwrap();
            window.show("Otter Tile · 等待显示器");
            assert!(window.stopped());
            assert!(!IsWindow(Some(window.hwnd)).as_bool());
            assert!(!strip_theme::modeless::tracks(window.hwnd));
            window.show("Otter Tile · 正在回收输出");
            window.hide();
        }
    }
}

#[test]
fn status_text_failure_keeps_stop_visible_and_retries_same_title_once() {
    unsafe {
        let window = StatusWindow::new().unwrap();
        let hwnd = window.hwnd;
        let label = "Otter Tile · 等待显示器";
        let title = || {
            let mut text = [0u16; 64];
            let length = GetWindowTextW(hwnd, &mut text) as usize;
            String::from_utf16(&text[..length]).unwrap()
        };
        TEXT_ATTEMPTS.with(|count| count.set(0));
        SetWindowSubclass(hwnd, Some(fail_first_text), 2, 0)
            .ok()
            .unwrap();

        window.show(label);
        assert!(IsWindowVisible(hwnd).as_bool());
        assert!(IsWindowVisible(GetDlgItem(Some(hwnd), 1).unwrap()).as_bool());
        assert_eq!(title(), "Otter Tile");
        window.show(label);
        assert_eq!(title(), label);
        window.show(label);
        assert_eq!(TEXT_ATTEMPTS.with(Cell::get), 2);
    }
}

#[test]
fn tile_graphite_wait_and_drain_reuse_one_stop_button_without_activating_output() {
    use crate::desktop::{modal_bitmap_fixture as fixture, workspace_window_fixture};
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = fixture::access_language();
        let foreground = GetForegroundWindow();
        let window = StatusWindow::new().unwrap();
        let hwnd = window.hwnd;
        let button = GetDlgItem(Some(hwnd), 1).unwrap();
        assert!(!IsWindowVisible(button).as_bool());
        for (id, sample) in [
            ("integration-tile-wait-display", "tile-stop"),
            ("integration-tile-draining", "tile-draining"),
        ] {
            let label = crate::ui_text::text(id);
            window.show(label);
            assert_eq!(window.label.get(), Some(label));
            assert!(IsWindowVisible(button).as_bool());
            fixture::recording_pair(hwnd, sample, true);
            assert_eq!(GetForegroundWindow(), foreground);
            assert_eq!(GetDlgItem(Some(hwnd), 1).unwrap(), button);
            assert_eq!(modal_shell::theme(button), Some(strip_theme::current()));
            let mut child = RECT::default();
            let mut client = RECT::default();
            GetWindowRect(button, &mut child).unwrap();
            GetClientRect(hwnd, &mut client).unwrap();
            let mut pos = POINT {
                x: child.left,
                y: child.top,
            };
            ScreenToClient(hwnd, &mut pos).ok().unwrap();
            assert_eq!((pos.x, pos.y), (px(hwnd, 18), px(hwnd, 56)));
            assert!(pos.y + child.bottom - child.top < client.bottom);
            assert_eq!(
                pos.x + child.right - child.left + px(hwnd, 18),
                client.right
            );
            if sample == "tile-stop" {
                window.hide();
                assert!(!IsWindowVisible(button).as_bool() && !window.stopped());
            }
        }
        SendMessageW(button, BM_CLICK, None, None);
        assert!(window.stopped());
        assert!(!IsWindow(Some(button)).as_bool() && !strip_theme::modeless::tracks(hwnd));
    });
}
