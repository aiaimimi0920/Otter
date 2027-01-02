//! Regression contracts for retiring the bottom triangle drawer into PinSettings Tab 3 (`节点`):
//! verifies `3 × 2` `[Relay, Endpoints, Notify]` / `[Upstream, Parameter, Run]` actions, single-row parameter editing,
//! and front-eye `portVisibility` toggling on real Application HWNDs.
use super::*;
use crate::win_prelude::gdi::*;
use desktop::{
    pin_layer_tree_view::find_ctrl,
    pin_node_inspector_layout::{compute_layout, row_rect},
    pin_node_inspector_view::node_window,
    pin_settings as settings,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[path = "workspace_pin_settings_disclosure_tests.rs"]
mod pin_settings;

unsafe fn app() -> Application {
    let mut app = super::super::tests::app();
    for doc in &app.documents {
        let _ = ShowWindow(doc.window.0, SW_SHOWNOACTIVATE);
    }
    app.sync_link_menus();
    app.sync_workspace_chrome(true);
    app
}

pub(super) unsafe fn art(app: &mut Application) {
    let (_listener, identity, _) = crate::loom_bridge_client::tests::fixture();
    let mut value = crate::loom_handshake::tests::fixture();
    value["capabilities"]["artDefinitions"][0]["outputs"] =
        serde_json::json!([{"name":"output","type":"image"}]);
    value["capabilities"]["artDefinitions"][0]["parameters"] = serde_json::json!([
        {"id":"steps","label":"步数","type":"integer","default":20,"min":1,"max":100,"step":1},
        {"id":"hires","label":"高清","type":"boolean","default":false},
        {"id":"text","label":"词","type":"string","default":"原值"}
    ]);
    let handshake = crate::loom_handshake::response(&serde_json::to_vec(&value).unwrap())
        .unwrap()
        .unwrap();
    *app.documents[0].state.selected_art.borrow_mut() =
        Some(desktop::capability_selection::Selection {
            execution: crate::graph_execution_config::Config {
                param_driven: false,
                ..Default::default()
            },
            identity: desktop::document_state::new_unit_id().unwrap(),
            parameters: crate::loom_parameter_state::Parameters::new(
                &handshake.capability(0).unwrap(),
            )
            .unwrap(),
            catalog: Rc::new(desktop::capability_job::Loaded {
                identity,
                handshake,
            }),
        });
    app.sync_link_menus();
    app.sync_workspace_chrome(true);
}

pub(super) unsafe fn text_edit(panel: HWND, expected: &str) -> HWND {
    struct Search<'a> {
        hwnd: HWND,
        expected: &'a str,
    }
    unsafe extern "system" fn find(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let result = &mut *(lp.0 as *mut Search<'_>);
        let mut class = [0; 32];
        let mut value = [0; 32];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let m = GetWindowTextW(hwnd, &mut value) as usize;
        if String::from_utf16_lossy(&class[..n]).eq_ignore_ascii_case("EDIT")
            && String::from_utf16_lossy(&value[..m]) == result.expected
        {
            result.hwnd = hwnd;
        }
        windows::core::BOOL::from(result.hwnd.is_invalid())
    }
    let mut result = Search {
        hwnd: HWND::default(),
        expected,
    };
    let _ = EnumChildWindows(
        Some(panel),
        Some(find),
        LPARAM(&mut result as *mut Search<'_> as isize),
    );
    assert!(!result.hwnd.is_invalid());
    result.hwnd
}

fn pack_pt(x: i32, y: i32) -> LPARAM {
    LPARAM(((x as i16 as u16 as usize) | ((y as i16 as u16 as usize) << 16)) as isize)
}

unsafe fn click_pt(hwnd: HWND, x: i32, y: i32) {
    let lp = pack_pt(x, y);
    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(lp));
    SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(lp));
}

unsafe fn open_node_tab(app: &Application) -> (HWND, HWND) {
    let doc = &app.documents[0];
    desktop::edit_mode::toolbar_mode(doc.window.0, &doc.state, true).unwrap();
    let _ = ShowWindow(doc.panel.0, SW_SHOWNOACTIVATE);
    settings::open_node(doc.window.0, &doc.state).unwrap();
    let root = settings::window(&doc.state).unwrap();
    let inspector = node_window(root).expect("Tab 3 Node inspector HWND");
    assert!(IsWindowVisible(root).as_bool() && IsWindowVisible(inspector).as_bool());
    (root, inspector)
}

unsafe fn pinned_app() -> Application {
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
    app.workspace
        .add_units([doc.state.unit_id.clone()])
        .unwrap();
    app.documents[0] = doc;
    let _ = ShowWindow(app.documents[0].window.0, SW_SHOWNOACTIVATE);
    app.sync_link_menus();
    app.sync_workspace_chrome(true);
    app
}

#[test]
fn bottom_triangle_drawer_is_retired_and_tab_3_node_grid_controls_pin_and_art_settings() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut app = pinned_app();
        let doc_hwnd = app.documents[0].window.0;
        selection::observe(&app.documents[0].state.chrome, doc_hwnd, WM_LBUTTONDOWN);
        app.sync_workspace_chrome(true);
        assert!(
            app.chrome.ui.drawers.borrow().is_empty(),
            "selecting a pin must never create a bottom triangle drawer"
        );

        let (root, inspector) = open_node_tab(&app);
        assert_eq!(
            SendMessageW(inspector, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(0))).0,
            HTCLIENT as isize,
            "node inspector STATIC window must be hittable for OS wheel and mouse routing"
        );
        // Verify 3 pure icon-only Row-1 tabs fit on 1 row inside the exact 164 DIP panel width.
        let mut root_rc = RECT::default();
        GetWindowRect(root, &mut root_rc).unwrap();
        let root_dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(root).max(96);
        let expected_w = ((164i64 * i64::from(root_dpi) + 48) / 96) as i32;
        assert_eq!(
            root_rc.right - root_rc.left,
            expected_w,
            "panel width must stay 164 DIP"
        );
        let mut tab_tops = Vec::new();
        for id in [
            settings::TAB_SETTINGS,
            settings::TAB_LAYERS,
            settings::TAB_NODE,
        ] {
            let btn = find_ctrl(root, i32::from(id) * 4).unwrap();
            let mut r = RECT::default();
            GetWindowRect(btn, &mut r).unwrap();
            tab_tops.push(r.top);
        }
        assert_eq!(tab_tops[0], tab_tops[1]);
        assert_eq!(tab_tops[1], tab_tops[2]);

        let mut cr = RECT::default();
        GetClientRect(inspector, &mut cr).unwrap();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(inspector).max(96);
        let layout = compute_layout(cr, 2, dpi);

        // Row 1 order = [0: Relay (3), 1: Endpoints (1), 2: Notify (2)].
        assert!(app.documents[0].state.accept_upstream.get());
        let c0 = layout.top_cells[0];
        click_pt(
            inspector,
            (c0.left + c0.right) / 2,
            (c0.top + c0.bottom) / 2,
        );
        assert!(!app.documents[0].state.accept_upstream.get());

        assert!(
            !app.documents[0]
                .state
                .node_settings
                .get()
                .hide_collapsed_endpoints
        );
        let c1 = layout.top_cells[1];
        click_pt(
            inspector,
            (c1.left + c1.right) / 2,
            (c1.top + c1.bottom) / 2,
        );
        assert!(
            app.documents[0]
                .state
                .node_settings
                .get()
                .hide_collapsed_endpoints
        );

        assert!(app.documents[0].state.node_settings.get().notify_downstream);
        let c2 = layout.top_cells[2];
        click_pt(
            inspector,
            (c2.left + c2.right) / 2,
            (c2.top + c2.bottom) / 2,
        );
        assert!(!app.documents[0].state.node_settings.get().notify_downstream);

        // Upgrade to Art Node and verify Row 2 = [3: Upstream, 4: Parameter, 5: ▶ Run].
        settings::close(&app.documents[0].state);
        art(&mut app);
        let (_root, inspector) = open_node_tab(&app);
        GetClientRect(inspector, &mut cr).unwrap();
        let layout = compute_layout(cr, 5, dpi);

        let before_up = app.documents[0]
            .state
            .selected_art
            .borrow()
            .as_ref()
            .unwrap()
            .execution
            .accepts_upstream_notification();
        let c3 = layout.top_cells[3];
        click_pt(
            inspector,
            (c3.left + c3.right) / 2,
            (c3.top + c3.bottom) / 2,
        );
        assert_eq!(
            app.documents[0]
                .state
                .selected_art
                .borrow()
                .as_ref()
                .unwrap()
                .execution
                .accepts_upstream_notification(),
            !before_up
        );

        let c4 = layout.top_cells[4];
        click_pt(
            inspector,
            (c4.left + c4.right) / 2,
            (c4.top + c4.bottom) / 2,
        );
        assert!(
            app.documents[0]
                .state
                .selected_art
                .borrow()
                .as_ref()
                .unwrap()
                .execution
                .param_driven
        );

        assert!(app.documents[0].state.pending_start.borrow().is_none());
        let c5 = layout.top_cells[5];
        click_pt(
            inspector,
            (c5.left + c5.right) / 2,
            (c5.top + c5.bottom) / 2,
        );
        assert!(app.documents[0].state.pending_start.borrow().is_some());

        app.shutdown();
    });
}

unsafe fn check_edit_brush(inspector: HWND, edit: HWND, field: u32, ink: u32) {
    let dc = CreateCompatibleDC(None);
    assert!(!dc.is_invalid());
    let brush = SendMessageW(
        inspector,
        WM_CTLCOLOREDIT,
        Some(WPARAM(dc.0 as usize)),
        Some(LPARAM(edit.0 as isize)),
    );
    let colors = (GetBkColor(dc), GetDCBrushColor(dc), GetTextColor(dc));
    assert!(DeleteDC(dc).as_bool());
    assert_eq!(brush.0, GetStockObject(DC_BRUSH).0 as isize);
    let bgr = desktop::modal_shell::bgr;
    assert_eq!(colors, (bgr(field), bgr(field), bgr(ink)));
}

unsafe fn check_live_node(inspector: HWND, edit: HWND) {
    use desktop::{
        modal_bitmap_fixture as fixture, pin_node_inspector_view::NODE_PAINTS, strip_theme,
    };
    use neuro_mini_ui::theme::{Face, Graphite, Interaction, Preference};
    use windows::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};

    let mut bounds = RECT::default();
    GetClientRect(inspector, &mut bounds).unwrap();
    let focus = GetFocus();
    SendMessageW(edit, EM_SETSEL, Some(WPARAM(2)), Some(LPARAM(2)));
    let caret = SendMessageW(edit, EM_GETSEL, None, None);
    strip_theme::publish(Preference::Dark);
    let _ = UpdateWindow(inspector);
    for (mode, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        let paints = NODE_PAINTS.get();
        strip_theme::publish(mode);
        let _ = UpdateWindow(inspector);
        assert!(NODE_PAINTS.get() > paints, "{suffix}: stale inspector");
        assert_eq!(text_edit(inspector, "草稿"), edit);
        assert!(IsWindowVisible(edit).as_bool());
        assert_eq!(GetFocus(), focus);
        assert_eq!(SendMessageW(edit, EM_GETSEL, None, None), caret);
        let c = theme.colors();
        check_edit_brush(inspector, edit, c.field, c.text);
        let (r, rgb) = fixture::client_rgb(inspector);
        assert_eq!(r, bounds);
        let run = theme.style(Face::Primary, Interaction::Idle, false);
        for color in [c.panel, c.field, c.accent, run.fill] {
            assert!(
                rgb.chunks_exact(3).any(|p| p == &color.to_be_bytes()[1..]),
                "{suffix}: missing node color {color:06x}"
            );
        }
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            fixture::save(&dir, &format!("layers-node-{suffix}"), c.panel, r, &rgb);
        }
    }
}

#[test]
fn node_tab_single_rows_edit_parameters_and_front_eye_toggles_port_visibility() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = desktop::modal_bitmap_fixture::access_language();
        let mut app = pinned_app();
        art(&mut app);
        let unit = app.documents[0].state.unit_id.clone();
        let (_root, inspector) = open_node_tab(&app);

        let snap = desktop::pin_node_inspector_model::capture(&app.documents[0].state);
        let steps_idx = snap.rows.iter().position(|r| r.id == "steps").unwrap();
        let hires_idx = snap.rows.iter().position(|r| r.id == "hires").unwrap();
        let out_idx = snap.rows.iter().position(|r| r.id == "out:output").unwrap();

        let mut cr = RECT::default();
        GetClientRect(inspector, &mut cr).unwrap();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(inspector).max(96);
        let layout = compute_layout(cr, snap.rows.len(), dpi);

        // 1. Exercise an uncommitted draft before either real edit queues a parameter trigger.
        // `param_driven` is checked by the scheduler, not by the Win32 callbacks.
        assert!(app.documents[0].state.pending_start.borrow().is_none());
        let text_idx = snap.rows.iter().position(|r| r.id == "text").unwrap();
        let r_text = row_rect(&layout, text_idx, 0);
        let value = || {
            app.documents[0]
                .state
                .selected_art
                .borrow()
                .as_ref()
                .unwrap()
                .parameters
                .get("text")
                .unwrap()
                .cloned()
        };
        let before = value();
        click_pt(
            inspector,
            r_text.right - 12,
            (r_text.top + r_text.bottom) / 2,
        );
        let edit = text_edit(inspector, "原值");
        SetWindowTextW(edit, windows::core::w!("草稿")).unwrap();
        check_live_node(inspector, edit);
        assert_eq!(value(), before);
        assert!(app.documents[0].state.pending_start.borrow().is_none());
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        assert!(!IsWindowVisible(edit).as_bool());
        assert_eq!(value(), before);
        assert!(app.documents[0].state.pending_start.borrow().is_none());

        // 2. Click numeric `▴` stepper on `steps` row (20 -> 21).
        let r_steps = row_rect(&layout, steps_idx, 0);
        click_pt(inspector, r_steps.right - 3, r_steps.top + 3);
        assert_eq!(
            app.documents[0]
                .state
                .selected_art
                .borrow()
                .as_ref()
                .unwrap()
                .parameters
                .get("steps")
                .flatten(),
            Some(&serde_json::json!(21))
        );

        // 3. Click boolean row `hires` (false -> true).
        let r_hires = row_rect(&layout, hires_idx, 0);
        click_pt(
            inspector,
            r_hires.right - 12,
            (r_hires.top + r_hires.bottom) / 2,
        );
        assert_eq!(
            app.documents[0]
                .state
                .selected_art
                .borrow()
                .as_ref()
                .unwrap()
                .parameters
                .get("hires")
                .flatten(),
            Some(&serde_json::json!(true))
        );

        {
            let state = &app.documents[0].state;
            let pending = state.pending_start.borrow();
            let request = pending
                .as_ref()
                .expect("committed parameters must queue a request");
            assert_eq!(
                request.trigger,
                crate::graph_execution_config::Trigger::Parameter { final_change: true }
            );
            assert!(request.stamp.matches(state));
        }

        // 4. Click front eye on `steps` and `output` to toggle external endpoint-rail visibility!
        assert_eq!(app.workspace.port_visibility(&unit).get("steps"), None);
        click_pt(
            inspector,
            r_steps.left + layout.eye_w / 2,
            (r_steps.top + r_steps.bottom) / 2,
        );
        app.process_port_settings();
        app.sync_link_menus();
        assert_eq!(
            app.workspace.port_visibility(&unit).get("steps"),
            Some(false)
        );

        let r_out = row_rect(&layout, out_idx, 0);
        click_pt(
            inspector,
            r_out.left + layout.eye_w / 2,
            (r_out.top + r_out.bottom) / 2,
        );
        app.process_port_settings();
        app.sync_link_menus();
        assert_eq!(
            app.workspace.port_visibility(&unit).get("output"),
            Some(false)
        );

        app.shutdown();
    });
}
