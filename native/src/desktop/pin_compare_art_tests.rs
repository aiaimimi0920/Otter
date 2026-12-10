use super::*;
use crate::desktop::{loom_output_batch, loom_result_state::image_wipe::Plan};
use serde_json::json;
use std::{rc::Rc, sync::atomic::AtomicBool};

fn select_wipe(state: &crate::desktop::State) {
    let (_listener, identity, _) = crate::loom_bridge_client::tests::fixture();
    let mut data = crate::loom_handshake::tests::fixture();
    let cap = &mut data["capabilities"]["artDefinitions"][0];
    cap["outputs"] = json!([
        {"name":"output","type":"image"},
        {"name":"comparison_image","type":"image"},
    ]);
    cap["metadata"]["capabilities"] = json!({
        "preview":"image-wipe","imageWipeOutputs":["output","comparison_image"],
    });
    let handshake = crate::loom_handshake::response(&serde_json::to_vec(&data).unwrap())
        .unwrap()
        .unwrap();
    *state.selected_art.borrow_mut() = Some(crate::desktop::capability_selection::Selection {
        execution: Default::default(),
        identity: UnitId::parse("test:comparison").unwrap(),
        parameters: crate::loom_parameter_state::Parameters::new(&handshake.capability(0).unwrap())
            .unwrap(),
        catalog: Rc::new(crate::desktop::capability_job::Loaded {
            identity,
            handshake,
        }),
    });
}

fn encode(size: [u32; 2], pixel: [u8; 4]) -> serde_json::Value {
    use base64::Engine;
    let image = crate::desktop::image::Image {
        width: size[0],
        height: size[1],
        pixels: pixel.repeat((size[0] * size[1]) as usize).into(),
    };
    let png = crate::desktop::export::png_raw(&image, &AtomicBool::new(false)).unwrap();
    json!({"kind":"inline_resource","mime":"image/png",
        "dataBase64":base64::engine::general_purpose::STANDARD.encode(&*png)})
}

fn commit(
    state: &crate::desktop::State,
    generation: u64,
    outputs: serde_json::Value,
    links: &[crate::workspace::Link],
) {
    let batch = loom_output_batch::decode(&outputs, None, &AtomicBool::new(false)).unwrap();
    let prepared = Plan::capture(state).unwrap().prepare(&batch, None);
    let request = crate::graph_requests::Request {
        id: UnitId::parse("request:wipe").unwrap(),
        generation,
    };
    let mut result = state.execution_results.borrow_mut();
    result.begin(request.clone());
    result.finish(&request, batch).unwrap();
    result.bind_image_wipe(prepared, links);
}

#[test]
fn native_art_wipe_displays_only_current_formal_images_without_a_popup_command() {
    use crate::desktop::pin_image_wipe as wipe;
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::super::tests::pins();
        let id = app.documents[1].state.unit_id.clone();
        let state = &app.documents[1].state;
        select_wipe(state);
        let a = encode([1, 2], [0, 0, 255, 255]);
        let b = encode([2, 1], [0, 128, 0, 128]);
        assert!(!wipe::active(state));
        commit(state, 1, json!({"output":a,"comparison_image":b}), &[]);
        assert!(wipe::active(state));
        {
            let results = state.execution_results.borrow();
            let frames = results.current_wipe_frames(state).unwrap();
            assert_eq!((frames[0].width, frames[0].height), (1, 2));
            assert_eq!((frames[1].width, frames[1].height), (2, 1));
            assert_eq!(frames[0].pixels[..4], [0, 0, 255, 255]);
            assert_eq!(frames[1].pixels[..4], [0, 128, 0, 128]);
            for (frame, port) in frames.iter().zip(["output", "comparison_image"]) {
                let formal = results.image_source(port).unwrap();
                assert!(frame.pixels.same_storage(&formal.image.pixels));
            }
        }
        assert_retired_command(&mut app, &id, 0x21e8);
        commit(&app.documents[1].state, 2, json!({"output":a}), &[]);
        assert!(
            !wipe::active(&app.documents[1].state),
            "the previous B port must not be matched against the new A"
        );
        app.shutdown();
    });
}

#[test]
fn native_art_wipe_paints_and_drags_on_the_same_pin_without_changing_ports() {
    use crate::desktop::pin_image_wipe as wipe;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::super::tests::pins();
        let doc = &app.documents[1];
        let state = &doc.state;
        let hwnd = doc.window.0;
        select_wipe(state);
        state.canvas.borrow_mut().software_renderer = true;
        let pack =
            |x: i32, y: i32| LPARAM((x as u16 as usize | ((y as u16 as usize) << 16)) as isize);
        let send = |msg, xy| SendMessageW(hwnd, msg, None, Some(xy));
        let hit = |x, y| {
            let mut point = POINT { x, y };
            assert!(ClientToScreen(hwnd, &mut point).as_bool());
            send(WM_NCHITTEST, pack(point.x, point.y)).0
        };
        assert_eq!(hit(30, 30), HTCAPTION as isize);
        let [a, b] = [[0, 0, 255, 255], [255, 0, 0, 255]];
        let link = crate::workspace::Link {
            id: UnitId::parse("test:wipe-link").unwrap(),
            from_unit: app.documents[2].state.unit_id.clone(),
            from_port: "image".into(),
            to_unit: state.unit_id.clone(),
            to_port: "reference".into(),
        };
        app.workspace.connect(link.clone()).unwrap();
        app.sync_link_menus();
        commit(
            state,
            1,
            json!({"output":encode([24,24], a),"comparison_image":encode([24,24], b)}),
            app.workspace.links(),
        );
        wipe::sync(hwnd, state);
        let stamp = state
            .execution_results
            .borrow()
            .image_wipe_stamp(state)
            .unwrap();
        let editor = state.canvas.borrow().editor.document_stamp();
        let pixels = |points: [(usize, usize); 3]| {
            send(WM_PAINT, LPARAM(0));
            assert!(state.error.borrow().is_none(), "{:?}", state.error.borrow());
            let p = state.canvas.borrow().read_wipe_for_test();
            points.map(|(x, y)| {
                let i = (y * p.size[0] as usize + x) * 4;
                <[u8; 4]>::try_from(&p.bytes[i..i + 4]).unwrap()
            })
        };
        let row = [(10, 12), (23, 12), (48, 12)];
        assert_eq!(pixels(row), [a, a, b]);
        let [vertical, horizontal, _] = pixels([(30, 12), (10, 52), (10, 12)]);
        assert_ne!(vertical, b);
        assert_ne!(horizontal, a);
        assert_eq!(hit(30, 30), HTCLIENT as isize);
        assert_eq!(hit(30, 52), HTCLIENT as isize);
        assert_eq!(hit(5, 30), HTCAPTION as isize);
        let menu = crate::desktop::context_menu::build(state).unwrap();
        assert_eq!(GetMenuState(menu.0, 0x21ea, MF_BYCOMMAND), u32::MAX);

        send(WM_LBUTTONDOWN, pack(30, 52));
        send(WM_LBUTTONUP, pack(30, 52));
        assert!(state.pin_image_wipe.divider().axis == wipe::Axis::X);
        assert_eq!(pixels(row), [a, a, b]);

        // Grab the parked horizontal handle at the intersection with the vertical line.
        send(WM_LBUTTONDOWN, pack(30, 52));
        assert!(state.pin_image_wipe.dragging());
        assert_eq!(GetCapture(), hwnd);
        send(WM_MOUSEMOVE, pack(30, 17));
        let column = [(10, 9), (10, 24), (10, 48)];
        assert_eq!(pixels(column), [a, b, b]);
        assert_eq!(hit(30, 30), HTCAPTION as isize);
        assert_eq!(hit(30, 17), HTCLIENT as isize);
        assert_eq!(hit(52, 30), HTCLIENT as isize);
        let [parked, active, old] = pixels([(52, 44), (10, 17), (30, 44)]);
        assert_ne!(parked, b);
        assert_ne!(active, b);
        assert_eq!(old, b);

        send(WM_LBUTTONDOWN, pack(52, 30));
        send(WM_MOUSEMOVE, pack(52, 35));
        assert_eq!(GetCapture(), hwnd);
        assert!(state.pin_image_wipe.divider().axis == wipe::Axis::Y);
        assert_eq!(pixels(column), [a, a, b]);
        send(WM_LBUTTONUP, pack(52, 35));
        assert_ne!(GetCapture(), hwnd);

        send(WM_LBUTTONDOWN, pack(52, 30));
        assert_eq!(GetCapture(), hwnd);
        send(WM_MOUSEMOVE, pack(17, 30));
        assert!(state.pin_image_wipe.divider().axis == wipe::Axis::X);
        assert_eq!(pixels(row), [a, b, b]);
        assert_eq!(hit(30, 35), HTCAPTION as isize);
        assert_eq!(hit(30, 52), HTCLIENT as isize);
        let [parked, active, old] = pixels([(38, 52), (17, 12), (52, 14)]);
        assert_ne!(parked, b);
        assert_ne!(active, b);
        assert_eq!(old, b);
        send(WM_LBUTTONUP, pack(17, 30));
        assert!(!state.pin_image_wipe.dragging());
        assert_ne!(GetCapture(), hwnd);
        assert!(stamp.matches(&state.execution_results.borrow()));
        assert!(editor.matches(&state.canvas.borrow().editor));
        assert!(app.pin_layout.comparison.is_none() && app.execution_jobs.is_empty());
        send(WM_LBUTTONDOWN, pack(17, 30));
        assert_eq!(GetCapture(), hwnd);
        app.workspace.remove_link(&link.id);
        app.sync_link_menus();
        wipe::sync(hwnd, state);
        assert!(!wipe::active(state));
        assert_ne!(GetCapture(), hwnd);
        assert_eq!(hit(17, 30), HTCAPTION as isize);
        assert!(stamp.matches(&state.execution_results.borrow()));
        app.shutdown();
    });
}
