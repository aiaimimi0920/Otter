use super::*;
use crate::desktop::{loom_output_batch, loom_result_state::image_wipe::Plan};
use serde_json::json;
use std::{rc::Rc, sync::atomic::AtomicBool};

#[test]
fn native_art_wipe_only_displays_two_current_formal_images_and_drag_uses_same_frames() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::super::tests::pins();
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
        let id = app.documents[0].state.unit_id.clone();
        let state = &app.documents[0].state;
        *state.selected_art.borrow_mut() = Some(crate::desktop::capability_selection::Selection {
            execution: Default::default(),
            identity: UnitId::parse("test:comparison").unwrap(),
            parameters: crate::loom_parameter_state::Parameters::new(
                &handshake.capability(0).unwrap(),
            )
            .unwrap(),
            catalog: Rc::new(crate::desktop::capability_job::Loaded {
                identity,
                handshake,
            }),
        });
        let stop = AtomicBool::new(false);
        let encode = |size: [u32; 2], pixel: [u8; 4]| {
            use base64::Engine;
            let image = crate::desktop::image::Image {
                width: size[0],
                height: size[1],
                pixels: pixel.repeat((size[0] * size[1]) as usize).into(),
            };
            let png = crate::desktop::export::png_raw(&image, &stop).unwrap();
            json!({"kind":"inline_resource","mime":"image/png",
                "dataBase64":base64::engine::general_purpose::STANDARD.encode(&*png)})
        };
        let a = encode([1, 2], [0, 0, 255, 255]);
        let b = encode([2, 1], [0, 128, 0, 128]);
        let commit = |state: &crate::desktop::State, generation, outputs| {
            let batch = loom_output_batch::decode(&outputs, None, &stop).unwrap();
            let prepared = Plan::capture(state).unwrap().prepare(&batch);
            let request = crate::graph_requests::Request {
                id: UnitId::parse("request:wipe").unwrap(),
                generation,
            };
            let mut result = state.execution_results.borrow_mut();
            result.begin(request.clone());
            result.finish(&request, batch).unwrap();
            result.bind_image_wipe(prepared);
        };
        assert!(super::super::Choices::capture(&app, &id, &[])
            .art_wipe
            .is_none());
        commit(state, 1, json!({"output":a,"comparison_image":b}));
        let stale_menu = menu::Snapshot::capture(&app, &id);
        let popup = crate::desktop::context_menu::Menu(CreatePopupMenu().unwrap());
        stale_menu.append(popup.0).unwrap();
        assert_ne!(
            GetMenuState(popup.0, super::super::ART_WIPE as u32, MF_BYCOMMAND),
            u32::MAX
        );
        assert!(stale_menu
            .execute(&mut app, &id, super::super::ART_WIPE)
            .unwrap());
        {
            let window = app.pin_layout.comparison.as_ref().unwrap();
            let hwnd = window.route.hwnd.get().unwrap();
            let frames = window
                .route
                .view
                .borrow()
                .as_ref()
                .unwrap()
                .frames
                .clone()
                .unwrap();
            assert_eq!((frames[0].width, frames[0].height), (1, 2));
            assert_eq!((frames[1].width, frames[1].height), (2, 1));
            assert_eq!(frames[0].pixels[..4], [0, 0, 255, 255]);
            assert_eq!(frames[1].pixels[..4], [0, 128, 0, 128]);
            let send = |msg, x| SendMessageW(hwnd, msg, None, Some(LPARAM(x)));
            send(WM_LBUTTONDOWN, 2);
            send(WM_MOUSEMOVE, 0);
            assert_eq!(window.route.view.borrow().as_ref().unwrap().split, 0.);
            send(WM_MOUSEMOVE, 32767);
            send(WM_LBUTTONUP, 32767);
            let view = window.route.view.borrow();
            let view = view.as_ref().unwrap();
            assert_eq!(view.split, 1.);
            assert!(std::sync::Arc::ptr_eq(
                &frames,
                view.frames.as_ref().unwrap()
            ));
        }
        commit(&app.documents[0].state, 2, json!({"output":a}));
        assert!(stale_menu
            .execute(&mut app, &id, super::super::ART_WIPE)
            .is_err());
        assert!(
            super::super::Choices::capture(&app, &id, &[])
                .art_wipe
                .is_none(),
            "the previous B port must not be matched against the new A"
        );
        app.shutdown();
    });
}
