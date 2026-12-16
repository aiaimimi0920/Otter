//! Hidden-HWND tests for frameless menus, corner hits, and feedback; no menus/dialogs shown on the test desktop.
use super::*;
use crate::{desktop::Apartment, live_frames::Source};
unsafe fn window() -> (Source<Texture>, LiveWindow) {
    let source = Source::new();
    let window = LiveWindow::new_at(
        source.subscribe().unwrap(),
        RECT {
            left: -500,
            top: -500,
            right: -372,
            bottom: -372,
        },
    )
    .unwrap();
    super::super::tests::publish(&source);
    SendMessageW(window.hwnd, WM_PAINT, None, None);
    (source, window)
}
#[test]
fn live_topmost_defaults_and_corner_command_respect_group_and_menu_guards() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        assert!(!is_topmost(HWND::default()));
        for positioned in [false, true] {
            let source = Source::new();
            let consumer = source.subscribe().unwrap();
            let window = if positioned {
                LiveWindow::new_at(
                    consumer,
                    RECT {
                        left: 10,
                        top: 20,
                        right: 138,
                        bottom: 148,
                    },
                )
            } else {
                LiveWindow::new(consumer, 128, 128)
            }
            .unwrap();
            let (hwnd, state) = (window.hwnd, &*window.state);
            let mut initial = RECT::default();
            GetWindowRect(hwnd, &mut initial).unwrap();
            let check = |expected: bool, enabled: bool| {
                let items = streamlined_items(hwnd, state);
                let item = items.iter().find(|i| i.command == TOPMOST_CMD).unwrap();
                assert_eq!(item.label, crate::ui_text::text("live-menu-topmost"));
                assert_eq!((item.checked, item.enabled), (expected, enabled));
                let flags =
                    GetMenuState(GetSystemMenu(hwnd, false), TOPMOST_CMD as u32, MF_BYCOMMAND);
                assert_ne!(flags, u32::MAX);
                assert_eq!(flags & MF_CHECKED.0 != 0, expected);
                assert_eq!(is_topmost(hwnd), expected);
                assert_eq!(state.chrome_flags(hwnd).unpinned_topmost, !expected);
                let mut rect = RECT::default();
                GetWindowRect(hwnd, &mut rect).unwrap();
                assert_eq!(rect, initial);
                assert!(!IsWindowVisible(hwnd).as_bool());
            };
            let toggle = || {
                SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(TOPMOST_CMD)), None);
            };
            check(true, true);
            toggle();
            check(false, true);
            for guard in [&state.group_locked, &state.group_hidden] {
                guard.set(true);
                toggle();
                check(false, false);
                guard.set(false);
            }
            show_with(hwnd, state, |_| {
                toggle();
                check(false, true);
                TOPMOST_CMD
            });
            check(true, true);
            SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(TOPMOST_CMD | 3)), None);
            check(false, true);
            toggle();
            check(true, true);
        }
    });
}

unsafe fn label(hwnd: HWND) -> String {
    let mut value = [0u16; 128];
    let count = GetMenuStringW(
        GetSystemMenu(hwnd, false),
        input::TOGGLE as u32,
        Some(&mut value),
        MF_BYCOMMAND,
    );
    String::from_utf16_lossy(&value[..count as usize])
}
#[test]
fn default_control_survives_suspend_but_menu_can_explicitly_stop_it() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let (_source, window) = window();
        window.allow_input().unwrap();
        window.request_default_input();
        assert_eq!(window.take_input_request(), Some(true));
        window.input_status(true, false, None);
        show_with(window.hwnd, &window.state, |_| {
            assert_eq!(
                label(window.hwnd),
                crate::ui_text::text("integration-stop-source-control")
            );
            input::TOGGLE
        });
        assert_eq!(window.take_input_request(), Some(false));
        assert_eq!(
            label(window.hwnd),
            crate::ui_text::text("integration-control-source")
        );
        show_with(window.hwnd, &window.state, |_| input::TOGGLE);
        assert_eq!(window.take_input_request(), Some(true));
        window.input_status(false, true, None);
        local::tests::with_keys(&[], || {
            SendMessageW(
                window.hwnd,
                WM_LBUTTONDOWN,
                None,
                Some(LPARAM(64 | (64 << 16))),
            );
            SendMessageW(
                window.hwnd,
                WM_LBUTTONUP,
                None,
                Some(LPARAM(64 | (64 << 16))),
            );
        });
        assert!(matches!(
            window.pop_input(),
            Some(crate::live_input::Event::Button { down: true, .. })
        ));
        assert!(matches!(
            window.pop_input(),
            Some(crate::live_input::Event::Button { down: false, .. })
        ));
        SendMessageW(
            window.hwnd,
            WM_LBUTTONUP,
            None,
            Some(LPARAM(64 | (64 << 16))),
        );
        assert!(window.pop_input().is_none());
    }
}
#[test]
fn live_frameless_menu_dispatches_existing_commands_and_rejects_closed_owner() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let (_source, window) = window();
        let style = WINDOW_STYLE(GetWindowLongPtrW(window.hwnd, GWL_STYLE) as u32);
        assert!(!style.contains(WS_CAPTION));
        assert!(!style.contains(WS_THICKFRAME));
        assert!(style.contains(WS_POPUP | WS_SYSMENU));
        let client = local::client_rect(window.hwnd).unwrap();
        let mut outer = RECT::default();
        GetWindowRect(window.hwnd, &mut outer).unwrap();
        assert_eq!(
            (
                outer.left,
                outer.top,
                outer.right - outer.left,
                outer.bottom - outer.top
            ),
            (
                client.x,
                client.y,
                client.width as i32,
                client.height as i32
            )
        );
        show_with(window.hwnd, &window.state, |_| 0x1fe0);
        assert!(window.take_freeze_request());
        show_with(window.hwnd, &window.state, |_| 0);
        assert!(!window.take_freeze_request());
        window.allow_input().unwrap();
        show_with(window.hwnd, &window.state, |_| {
            local::tests::with_keys(&[VK_MENU], || {
                SendMessageW(
                    window.hwnd,
                    WM_LBUTTONDOWN,
                    None,
                    Some(LPARAM(8 | (8 << 16))),
                );
            });
            local::tests::wheel(window.hwnd, &[VK_MENU], -120, (-436, -436));
            SendMessageW(
                window.hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(input::TOGGLE)),
                None,
            );
            assert!(window.state.drag.get().is_none());
            assert_eq!(window.opacity(), 1.0);
            assert_ne!(window.take_input_request(), Some(true));
            0
        });
        show_with(window.hwnd, &window.state, |_| {
            DestroyWindow(window.hwnd).unwrap();
            0x1fe0
        });
        assert!(!window.take_freeze_request());
        assert!(!window.state.menu_open.get());
    }
}
#[test]
fn live_yellow_l_corner_moves_but_inner_square_stays_source_owned() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let (_source, window) = window();
        local::tests::with_keys(&[], || {
            SendMessageW(
                window.hwnd,
                WM_LBUTTONDOWN,
                None,
                Some(LPARAM(1 | (10 << 16))),
            );
        });
        assert!(window.state.drag.get().is_some());
        local::drag::cancel(window.hwnd, &window.state);
        window.input_status(true, false, None);
        local::tests::with_keys(&[], || {
            SendMessageW(
                window.hwnd,
                WM_LBUTTONDOWN,
                None,
                Some(LPARAM(8 | (8 << 16))),
            );
        });
        assert!(window.state.drag.get().is_none());
        assert!(window.pop_input().is_some());
        input::cancel(window.hwnd, &window.state);
        window.input_status(true, false, None);
        SendMessageW(
            window.hwnd,
            WM_RBUTTONDOWN,
            None,
            Some(LPARAM(8 | (8 << 16))),
        );
        SendMessageW(window.hwnd, WM_RBUTTONUP, None, Some(LPARAM(8 | (8 << 16))));
        assert!(window.pop_input().is_some());
        assert!(window.pop_input().is_some());
        SendMessageW(
            window.hwnd,
            WM_RBUTTONDOWN,
            None,
            Some(LPARAM(1 | (10 << 16))),
        );
        assert_eq!(window.take_input_request(), Some(false));
        assert!(window.pop_input().is_none());
        assert_ne!(GetCapture(), window.hwnd);
    }
}
#[test]
fn live_frameless_alt_delete_uses_recycle_close_and_failure_notice_is_deduplicated() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let (_source, window) = window();
        window.allow_input().unwrap();
        window.input_status(false, true, None);
        assert_eq!(
            label(window.hwnd),
            crate::ui_text::text("integration-source-control-pending")
        );
        window.input_status(true, false, None);
        assert_eq!(
            label(window.hwnd),
            crate::ui_text::text("integration-stop-source-control")
        );
        window.input_status(false, false, None);
        window.input_failure();
        assert_eq!(
            label(window.hwnd),
            crate::ui_text::text("integration-source-control-failed")
        );
        assert!(window.take_input_notice());
        for _ in 0..2 {
            window.input_status(false, false, None);
            let mut title = [0u16; 64];
            let length = GetWindowTextW(window.hwnd, &mut title) as usize;
            assert_eq!(
                String::from_utf16_lossy(&title[..length]),
                crate::ui_text::text("integration-live-control-unavailable")
            );
            assert!(!window.take_input_notice());
        }
        window.input_failure();
        assert!(!window.take_input_notice());
        window.input_status(false, true, None);
        assert!(!window.take_input_notice());
        window.input_failure();
        assert!(window.take_input_notice());
        window.enable_recycle_close();
        local::tests::with_keys(&[VK_MENU], || {
            SendMessageW(
                window.hwnd,
                WM_SYSKEYDOWN,
                Some(WPARAM(VK_DELETE.0 as usize)),
                None,
            );
        });
        assert!(window.is_alive());
        assert!(window.take_recycle_request());
    }
}
#[test]
fn live_board_command_is_distinct_from_source_toggle_and_recovers_input() {
    use crate::desktop::composition::live::board::LIVE_BOARD_CMD;
    let _apartment = Apartment::new().unwrap();
    assert_ne!(LIVE_BOARD_CMD & 0xfff0, input::TOGGLE & 0xfff0);
    unsafe {
        let (_source, window) = window();
        window.allow_input().unwrap();
        window.request_default_input();
        assert_eq!(window.take_input_request(), Some(true));
        window.input_status(true, false, None);

        // Opening `LiveBoard` suspends source input while drawing is active.
        SendMessageW(
            window.hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(LIVE_BOARD_CMD)),
            None,
        );
        assert!(window.state.pin.board.is_active());
        assert!(window.state.pin.board.blocks_source_input());
        assert_eq!(window.take_input_request(), Some(false));

        // Closing `LiveBoard` immediately re-arms source-control resume (`request == Some(true)`).
        SendMessageW(
            window.hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(LIVE_BOARD_CMD)),
            None,
        );
        assert!(!window.state.pin.board.is_active());
        assert!(!window.state.pin.board.blocks_source_input());
        assert_eq!(window.take_input_request(), Some(true));

        // Selecting a corner never spawns a floating `LiveBoard` trigger pill inside the Live Pin surface.
        window.state.pin.selected.set(true);
        SendMessageW(
            window.hwnd,
            WM_LBUTTONDOWN,
            None,
            Some(LPARAM(64 | (16 << 16))),
        );
        assert!(!window.state.pin.board.is_active());
        window.state.pin.selected.set(false);

        // Streamlined themed menu keeps only high-frequency actions and reflects toggle checkmarks.
        let win_cmds: Vec<usize> = streamlined_items(window.hwnd, &window.state)
            .into_iter()
            .filter(|item| !item.separator)
            .map(|item| item.command)
            .collect();
        assert_eq!(
            win_cmds,
            vec![
                input::TOGGLE,
                LIVE_BOARD_CMD,
                TOPMOST_CMD,
                0x1fe0,
                0x1fd0,
                0x1fc0
            ]
        );
        let (_region_source, region_win) = self::window();
        let region_cmds: Vec<usize> = streamlined_items(region_win.hwnd, &region_win.state)
            .into_iter()
            .filter(|item| !item.separator)
            .map(|item| item.command)
            .collect();
        assert_eq!(
            region_cmds,
            vec![LIVE_BOARD_CMD, TOPMOST_CMD, 0x1fe0, 0x1fd0, 0x1fc0]
        );

        // A queued menu selection must not start source control after drawing has taken over.
        region_win.allow_input().unwrap();
        let command = |id| SendMessageW(region_win.hwnd, WM_SYSCOMMAND, Some(WPARAM(id)), None);
        command(LIVE_BOARD_CMD);
        assert!(region_win.state.pin.board.blocks_source_input());
        assert!(
            !streamlined_items(region_win.hwnd, &region_win.state)
                .into_iter()
                .find(|item| item.command == input::TOGGLE)
                .unwrap()
                .enabled
        );
        let _ = region_win.take_input_request();
        command(input::TOGGLE);
        assert_eq!(region_win.take_input_request(), None);
        assert!(!region_win.state.input.borrow().desired);
        command(LIVE_BOARD_CMD);
        command(input::TOGGLE);
        assert_eq!(region_win.take_input_request(), Some(true));

        let hot = || window.state.chrome_flags(window.hwnd).corner_hovered;
        for exit in [windows::Win32::UI::Controls::WM_MOUSELEAVE, WM_MOUSEMOVE] {
            SendMessageW(window.hwnd, WM_MOUSEMOVE, None, Some(LPARAM(2 | (2 << 16))));
            assert!(hot());
            SendMessageW(window.hwnd, exit, None, Some(LPARAM(8 | (8 << 16))));
            assert!(!hot());
        }
    }
}
