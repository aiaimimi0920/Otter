//! Exercise the real native port strips and their queued graph transaction.
use super::*;
use windows::Win32::Graphics::Gdi::{ScreenToClient, UpdateWindow};

unsafe fn send(hwnd: HWND, msg: u32, point: Point) {
    let mut local = POINT {
        x: point.x,
        y: point.y,
    };
    ScreenToClient(hwnd, &mut local).ok().unwrap();
    let lp = LPARAM((local.x as u16 as isize) | ((local.y as u16 as isize) << 16));
    SendMessageW(hwnd, msg, Some(WPARAM(1)), Some(lp));
}

pub(in crate::desktop) unsafe fn drag_reference(app: &mut Application, body: bool) {
    // Keep source, target and B on separate owned HWNDs, with room for their port strips.
    for (doc, (x, y)) in app.documents.iter().zip([(40, 70), (540, 145), (40, 345)]) {
        SetWindowPos(
            doc.window.0,
            None,
            x,
            y,
            240,
            180,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        doc.show_content(SW_SHOWNOACTIVATE);
    }
    app.sync_link_menus();
    app.sync_workspace_chrome(true);
    let ui = &app.chrome.ui;
    let scene = ui.scene.borrow().clone().unwrap();
    let reference = scene.catalog.endpoints[1]
        .inputs
        .iter()
        .position(|name| name == "reference")
        .expect("Image B port");
    let from = Port {
        node: 2,
        side: Side::Output,
        index: 0,
    };
    let to = Port {
        node: 1,
        side: Side::Input,
        index: reference,
    };
    let strip = |port: Port| {
        ui.input_windows
            .borrow()
            .iter()
            .find(|(_, endpoint, side)| *endpoint == port.node && *side == port.side)
            .unwrap()
            .0
    };
    let paint = || {
        for hwnd in app.chrome.handles() {
            UpdateWindow(hwnd).ok().unwrap();
        }
    };
    paint();
    if body {
        let Point { x, y } = ui.point(to).unwrap();
        let anchor = Point { x: x - 8, y };
        send(strip(to), WM_LBUTTONDOWN, anchor);
        send(strip(to), WM_LBUTTONUP, anchor);
        assert!(port_visual::layout(ui, to).unwrap().expanded);
        paint();
    }
    let Point { x, y } = ui.point(from).unwrap();
    let start = Point { x: x + 8, y };
    let layout = port_visual::layout(ui, to).unwrap();
    let end = if body {
        let frame = layout.body;
        Point {
            x: frame.x + frame.width / 4,
            y: frame.y + frame.height / 2,
        }
    } else {
        let (x, y) = layout.connection();
        Point { x: x - 8, y }
    };
    assert_eq!(port_visual::anchor_hit(ui, to, end), !body);
    assert!(!port_visual::action_hit(ui, to, end));
    assert_eq!(
        WindowFromPoint(POINT { x: end.x, y: end.y }),
        strip(to),
        "pointer must reach the actual B input window"
    );
    let source = strip(from);
    assert_eq!(
        WindowFromPoint(POINT {
            x: start.x,
            y: start.y
        }),
        source,
        "pointer must reach the actual B output window"
    );
    send(source, WM_LBUTTONDOWN, start);
    send(source, WM_MOUSEMOVE, end);
    send(source, WM_LBUTTONUP, end);
    assert!(ui.pending.borrow().is_some(), "Image B drop was discarded");
    app.pending_link_changes();
    let links = app.workspace.links();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].to_port, "input");
    assert_eq!(links[1].to_port, "reference");
    assert_eq!(links[1].from_unit, app.documents[2].state.unit_id);
}

#[test]
fn image_wipe_reference_accepts_native_drop_on_label_and_anchor() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = desktop::Apartment::new().unwrap();
        use desktop::node_menu::art_picker::tests as fixture;
        for body in [false, true] {
            let instance = desktop::workspace_window_fixture::register();
            let image = desktop::image::Image {
                width: 240,
                height: 180,
                pixels: [0, 0, 255, 255].repeat(240 * 180).into(),
            };
            let state = State::new(Some(image.clone()), true).unwrap();
            let doc = DocumentWindow::create(instance, state, false).unwrap();
            let mut app = Application::new(instance, doc);
            let catalog = fixture::catalog(|raw| {
                let art = &mut raw["capabilities"]["artDefinitions"][0];
                art["inputs"] = serde_json::json!([
                    {"name":"input","type":"image"},
                    {"name":"reference","label":"Image B","type":"image","exposePort":true}
                ]);
                art["outputs"] = serde_json::json!([
                    {"name":"output","type":"image"}
                ]);
                art["metadata"] = serde_json::json!({"capabilities":{
                    "preview":"image-wipe","imageWipeInputs":["input","reference"]
                }});
            });
            let unit = app.documents[0].state.unit_id.clone();
            let source = super::super::add_art::source::Source::capture(&app, &unit).unwrap();
            app.create_backend_art(&source, catalog, 0, |_| true)
                .unwrap();
            app.documents[1].state.pending_start.borrow_mut().take();
            app.add_state(State::new(Some(image), true).unwrap(), false)
                .unwrap();
            drag_reference(&mut app, body);
            assert_eq!(
                app.documents[1]
                    .state
                    .link_catalog
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .endpoints[1]
                    .outputs,
                ["output"]
            );
            assert!(app.documents[1].state.pending_start.borrow().is_some());
            app.shutdown();
        }
    });
}
