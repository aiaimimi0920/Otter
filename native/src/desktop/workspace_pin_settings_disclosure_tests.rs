//! Actual toolbar pin settings exclude endpoints, leave zero bottom triangle drawers, and clear all four white borders.
use super::*;
use desktop::pin_settings as settings;

unsafe fn fixture() -> Application {
    let mut app = app();
    let doc = app
        .prepare_window(
            State::new(
                Some(crate::image_decode::Image {
                    width: 240,
                    height: 180,
                    pixels: vec![255; 240 * 180 * 4].into(),
                }),
                true,
            )
            .unwrap(),
            false,
        )
        .unwrap();
    app.documents[0] = doc;
    let doc = &app.documents[0];
    let _ = ShowWindow(doc.window.0, SW_SHOWNOACTIVATE);
    desktop::edit_mode::toolbar_mode(doc.window.0, &doc.state, true).unwrap();
    let _ = ShowWindow(doc.panel.0, SW_SHOWNOACTIVATE);
    app.sync_link_menus();
    app.sync_workspace_chrome(true);
    app
}

unsafe fn settings_click(app: &Application) -> HWND {
    let doc = &app.documents[0];
    let button = GetDlgItem(Some(doc.panel.0), 0x6100).unwrap();
    assert!(IsWindowVisible(button).as_bool() && IsWindowEnabled(button).as_bool());
    SendMessageW(button, BM_CLICK, None, None);
    let mut message = MSG::default();
    while PeekMessageW(
        &mut message,
        Some(doc.window.0),
        desktop::tool_panel::EXECUTE,
        desktop::tool_panel::EXECUTE,
        PM_REMOVE,
    )
    .as_bool()
    {
        DispatchMessageW(&message);
    }
    let hwnd = settings::window(&doc.state).unwrap();
    assert!(settings::is_open(&doc.state) && IsWindowVisible(hwnd).as_bool());
    hwnd
}

pub(super) unsafe fn endpoint_click(ui: &Ui, target: Port) {
    let row = port_visual::layout(ui, target).unwrap();
    let (x, y) = row.connection();
    let hwnd = ui
        .input_windows
        .borrow()
        .iter()
        .find(|(_, n, s)| *n == target.node && *s == target.side)
        .unwrap()
        .0;
    let mut p = POINT {
        x: x + if target.side == Side::Input { -8 } else { 8 },
        y,
    };
    ScreenToClient(hwnd, &mut p).ok().unwrap();
    let lp = LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16));
    SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(lp));
    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(lp));
}

fn port(side: Side) -> Port {
    Port {
        node: 0,
        side,
        index: 0,
    }
}
fn expanded(app: &Application, port: Port) -> bool {
    disclosure::expanded(
        &app.chrome.ui,
        port,
        &app.chrome.ui.node(port.node).unwrap(),
    )
}
unsafe fn tab(app: &mut Application) {
    let doc = &app.documents[0];
    SendMessageW(
        doc.window.0,
        WM_KEYDOWN,
        Some(WPARAM(VK_TAB.0 as usize)),
        None,
    );
    assert!(doc.state.parameters_ui.toggle.get());
    app.process_parameter_panels(true);
    app.sync_workspace_chrome(true);
}

#[test]
fn real_pin_settings_and_both_endpoint_sides_exclude_each_other_synchronously() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut app = fixture();
        app.add_window(false).unwrap();
        let _ = ShowWindow(app.documents[1].window.0, SW_SHOWNOACTIVATE);
        app.sync_link_menus();
        app.sync_workspace_chrome(true);
        assert!(app.chrome.ui.drawers.borrow().is_empty());
        let other = Port {
            node: 1,
            ..port(Side::Output)
        };
        endpoint_click(&app.chrome.ui, other);
        for side in [Side::Input, Side::Output] {
            let target = port(side);
            let settings = settings_click(&app);
            endpoint_click(&app.chrome.ui, target);
            assert!(expanded(&app, target));
            assert!(!settings::is_open(&app.documents[0].state));
            assert!(
                !IsWindowVisible(settings).as_bool(),
                "actual pin settings must hide before endpoint publication"
            );
            settings_click(&app);
            for side in [Side::Input, Side::Output] {
                assert!(
                    !expanded(&app, port(side)),
                    "settings must collapse local endpoint overrides immediately"
                );
            }
            app.sync_workspace_chrome(true);
            assert!(settings::is_open(&app.documents[0].state));
            assert!(expanded(&app, other));
            settings::close(&app.documents[0].state);
        }
        app.shutdown();
    });
}

#[test]
fn parameter_focus_restores_existing_draft_and_closes_real_settings_only() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut app = fixture();
        art(&mut app);
        tab(&mut app);
        assert!(app.chrome.ui.drawers.borrow().is_empty());
        let edit = text_edit(app.documents[0].state.parameters_ui.window(), "原值");
        SetWindowTextW(edit, w!("保留草稿")).unwrap();
        let settings = settings_click(&app);
        app.sync_workspace_chrome(true);
        assert!(!IsWindowVisible(edit).as_bool());
        let index = app
            .chrome
            .ui
            .scene
            .borrow()
            .as_ref()
            .unwrap()
            .catalog
            .endpoints[0]
            .inputs
            .len()
            - 1;
        assert!(parameter_rail::request(
            &app.chrome.ui,
            Port {
                index,
                ..port(Side::Input)
            },
            true
        ));
        assert!(!IsWindowVisible(settings).as_bool());
        app.sync_workspace_chrome(true);
        assert_eq!(
            text_edit(app.documents[0].state.parameters_ui.window(), "保留草稿"),
            edit
        );
        assert!(IsWindowVisible(edit).as_bool());
        assert_eq!(GetFocus(), edit);
        assert!(app.documents[0].state.pending_start.borrow().is_none());
        app.shutdown();
    });
}

#[test]
fn attached_bars_and_settings_clear_all_four_white_borders_with_zero_bottom_drawer() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut app = fixture();
        selection::observe(
            &app.documents[0].state.chrome,
            app.documents[0].window.0,
            WM_LBUTTONDOWN,
        );
        app.sync_workspace_chrome(true);
        assert!(
            app.chrome.ui.drawers.borrow().is_empty(),
            "retired bottom triangle drawer must never spawn below pins"
        );
        {
            let doc = &app.documents[0];
            desktop::context_menu::execute(doc.window.0, &doc.state, 0x52).unwrap();
            desktop::tool_panel::refresh(doc.window.0);
        }
        let settings = settings_click(&app);
        let host = app.documents[0].window.0;
        let panel = app.documents[0].panel.0;
        let secondary = neuro_mini_ui::property_window(panel).expect("rectangle property strip");
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(host).max(96);
        let pad = desktop::pin_border_style::width(dpi) as i32;
        assert!(pad >= 2);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert!(
            GetMonitorInfoW(MonitorFromWindow(host, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
        );
        let work = info.rcWork;
        let assert_disjoint = |name: &str, outer: RECT, rect: RECT| {
            assert!(
                rect.right <= outer.left
                    || rect.left >= outer.right
                    || rect.bottom <= outer.top
                    || rect.top >= outer.bottom,
                "{name} ({rect:?}) overlapped outer white-border frame ({outer:?})"
            );
        };
        SetWindowPos(
            host,
            None,
            work.left + 360,
            work.top + 220,
            240,
            180,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        app.sync_workspace_chrome(true);
        let (mut pin, mut bar, mut sec, mut side) = (
            RECT::default(),
            RECT::default(),
            RECT::default(),
            RECT::default(),
        );
        GetWindowRect(host, &mut pin).unwrap();
        GetWindowRect(panel, &mut bar).unwrap();
        GetWindowRect(secondary, &mut sec).unwrap();
        GetWindowRect(settings, &mut side).unwrap();
        assert_eq!(bar.bottom, pin.top - pad, "top border clearance");
        assert_eq!(sec.bottom, bar.top, "secondary stacked above primary");
        assert_eq!(side.right, pin.left - pad, "left border clearance");
        assert_eq!(side.top, pin.top - pad, "sidebar aligned with outer top");

        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        for &(x, y, expect_right, expect_below) in &[
            (work.left + 380, work.top + 240, false, false),
            (work.left + 12, work.top + 240, true, false),
            (work.left + 12, work.top + 14, true, true),
        ] {
            SetWindowPos(
                host,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            let outer = RECT {
                left: x - pad,
                top: y - pad,
                right: x + 240 + pad,
                bottom: y + 180 + pad,
            };
            GetWindowRect(panel, &mut bar).unwrap();
            GetWindowRect(secondary, &mut sec).unwrap();
            GetWindowRect(settings, &mut side).unwrap();
            for (name, r) in [
                ("edit_strip", bar),
                ("secondary_strip", sec),
                ("pin_settings", side),
            ] {
                assert_disjoint(name, outer, r);
            }
            if expect_right {
                assert_eq!(side.left, outer.right, "right border clearance");
            } else {
                assert_eq!(side.right, outer.left, "left border clearance");
            }
            if expect_below {
                assert_eq!(sec.top, outer.bottom, "bottom border clearance");
                assert_eq!(bar.top, sec.bottom);
            } else {
                assert_eq!(bar.bottom, outer.top, "top border clearance");
            }
        }
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        app.shutdown();
    });
}
