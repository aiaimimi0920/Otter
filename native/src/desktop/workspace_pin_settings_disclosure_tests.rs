//! Actual toolbar pin settings exclude endpoints; triangle drawers are independent, and messages target test-owned HWNDs only.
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
    unsafe {
        let mut app = fixture();
        app.add_window(false).unwrap();
        let _ = ShowWindow(app.documents[1].window.0, SW_SHOWNOACTIVATE);
        app.sync_link_menus();
        app.sync_workspace_chrome(true);
        let other = Port {
            node: 1,
            ..port(Side::Output)
        };
        presentation::endpoint_click(&app.chrome.ui, other);
        for side in [Side::Input, Side::Output] {
            let target = port(side);
            let settings = settings_click(&app);
            presentation::endpoint_click(&app.chrome.ui, target);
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
    }
}

#[test]
fn tab_and_settings_exchange_side_content_without_collapsing_the_bottom_drawer() {
    unsafe {
        let mut app = fixture();
        let open = select(&mut app);
        click(&open, DRAWER_TOGGLE);
        app.sync_workspace_chrome(true);
        let settings = settings_click(&app);
        tab(&mut app);
        assert!(expanded(&app, port(Side::Output)));
        assert!(!IsWindowVisible(settings).as_bool());
        assert!(open.data.open.get());
        settings_click(&app);
        assert!(!expanded(&app, port(Side::Output)));
        assert!(!app.documents[0].state.parameters_ui.expanded.get());
        // Tab may expose drawers independently of node selection; settings changes must not revoke this Tab visibility intent.
        app.chrome.ui.selected.borrow_mut().clear();
        app.sync_workspace_chrome(true);
        assert!(
            open.data.open.get(),
            "side settings must not collapse the bottom drawer"
        );
        assert!(IsWindowVisible(open.window.0).as_bool());
        click(&open, DRAWER_TOGGLE);
        app.sync_workspace_chrome(true);
        click(&open, DRAWER_TOGGLE);
        app.sync_workspace_chrome(true);
        assert!(settings::is_open(&app.documents[0].state));
        assert!(open.data.open.get());
        app.shutdown();
    }
}

#[test]
fn parameter_focus_restores_existing_draft_and_closes_real_settings_only() {
    unsafe {
        let mut app = fixture();
        art(&mut app);
        let open = select(&mut app);
        tab(&mut app);
        let edit = text_edit(app.documents[0].state.parameters_ui.window(), "原值");
        SetWindowTextW(edit, w!("保留草稿")).unwrap();
        let settings = settings_click(&app);
        app.sync_workspace_chrome(true);
        assert!(!IsWindowVisible(edit).as_bool());
        assert!(open.data.open.get());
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
        assert!(open.data.open.get());
        app.sync_workspace_chrome(true);
        assert_eq!(
            text_edit(app.documents[0].state.parameters_ui.window(), "保留草稿"),
            edit
        );
        assert!(IsWindowVisible(edit).as_bool());
        assert_eq!(GetFocus(), edit);
        assert!(app.documents[0].state.pending_start.borrow().is_none());
        app.shutdown();
    }
}

#[test]
fn attached_bars_settings_and_drawer_clear_all_four_white_borders_stationary_and_moving() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut app = fixture();
        let open = select(&mut app);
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
            GetMonitorInfoW(MonitorFromWindow(host, MONITOR_DEFAULTTONEAREST), &mut info,)
                .as_bool()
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
        // 1. Interior placement: top primary+secondary strips, left PinSettings, bottom drawer.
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
        let (mut pin, mut bar, mut sec, mut side, mut drawer) = (
            RECT::default(),
            RECT::default(),
            RECT::default(),
            RECT::default(),
            RECT::default(),
        );
        GetWindowRect(host, &mut pin).unwrap();
        GetWindowRect(panel, &mut bar).unwrap();
        GetWindowRect(secondary, &mut sec).unwrap();
        GetWindowRect(settings, &mut side).unwrap();
        GetWindowRect(open.window.0, &mut drawer).unwrap();
        assert_eq!(bar.bottom, pin.top - pad, "top border clearance");
        assert_eq!(sec.bottom, bar.top, "secondary stacked above primary");
        assert_eq!(side.right, pin.left - pad, "left border clearance");
        assert_eq!(side.top, pin.top - pad, "sidebar aligned with outer top");
        assert_eq!(drawer.top, pin.bottom + pad, "bottom border clearance");

        // 2. Dragging across interior, left-edge (right-side PinSettings), and top-edge (bottom-flipped strips).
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
            GetWindowRect(open.window.0, &mut drawer).unwrap();
            for (name, r) in [
                ("edit_strip", bar),
                ("secondary_strip", sec),
                ("pin_settings", side),
                ("node_drawer", drawer),
            ] {
                assert_disjoint(name, outer, r);
            }
            if expect_right {
                assert_eq!(side.left, outer.right, "right border clearance");
            } else {
                assert_eq!(side.right, outer.left, "left border clearance");
            }
            if expect_below {
                assert_eq!(
                    sec.top, outer.bottom,
                    "bottom border clearance with secondary"
                );
                assert_eq!(bar.top, sec.bottom);
            } else {
                assert_eq!(bar.bottom, outer.top, "top border clearance");
            }
            assert_eq!(
                drawer.top, outer.bottom,
                "bottom drawer clears moving border"
            );
        }
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);

        // 3. Hiding borders (Mode::None) removes the pad; restoring Mode::All restores all four pads.
        SetWindowPos(
            host,
            None,
            work.left + 360,
            work.top + 220,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        app.chrome.ui.mode.set(Mode::None);
        app.sync_workspace_chrome(true);
        desktop::tool_panel::follow(host, &app.documents[0].state, WM_WINDOWPOSCHANGED);
        GetWindowRect(host, &mut pin).unwrap();
        GetWindowRect(panel, &mut bar).unwrap();
        GetWindowRect(settings, &mut side).unwrap();
        GetWindowRect(open.window.0, &mut drawer).unwrap();
        assert_eq!(bar.bottom, pin.top);
        assert_eq!(side.right, pin.left);
        assert_eq!(drawer.top, pin.bottom);

        app.chrome.ui.mode.set(Mode::All);
        app.sync_workspace_chrome(true);
        desktop::tool_panel::follow(host, &app.documents[0].state, WM_WINDOWPOSCHANGED);
        GetWindowRect(panel, &mut bar).unwrap();
        GetWindowRect(settings, &mut side).unwrap();
        GetWindowRect(open.window.0, &mut drawer).unwrap();
        assert_eq!(bar.bottom, pin.top - pad);
        assert_eq!(side.right, pin.left - pad);
        assert_eq!(drawer.top, pin.bottom + pad);
        app.shutdown();
    });
}
