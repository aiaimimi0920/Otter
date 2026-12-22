//! Import admission is transactional even when a named group has become locked.
use super::*;
use crate::desktop::{open_image::PreparedDocument, workspace_window_fixture as fixture};

#[test]
fn positioned_pin_joins_one_group_and_locked_rejection_keeps_workspace_unchanged() {
    fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let instance = fixture::register();
        let image = || crate::image_decode::Image {
            width: 96,
            height: 64,
            pixels: [20, 40, 60, 255].repeat(96 * 64).into(),
        };
        let initial =
            DocumentWindow::create(instance, State::new(Some(image()), true).unwrap(), false)
                .unwrap();
        let mut app = Application::new(instance, initial);
        let add = |app: &mut Application| {
            let mut pin = PreparedDocument::from_image(image(), true).unwrap();
            pin.paste_origin = Some(POINT { x: 42, y: 53 });
            app.add_grouped(vec![pin], false, Some("Review".into()))
        };
        let response = crate::desktop::otter_cli_dispatch::pin(
            &mut app,
            false,
            otter_core::cli_protocol::PinReq {
                image_path: "test.png".into(),
                group: Some("Review".into()),
                x: Some(42),
                y: Some(53),
                json: true,
            },
            image(),
        )
        .unwrap()
        .data
        .unwrap();
        assert_eq!(
            response["unitId"],
            app.documents[1].state.unit_id.to_string()
        );
        assert_eq!(response["position"], serde_json::json!({"x":42,"y":53}));
        add(&mut app).unwrap();
        assert_eq!(app.workspace.groups().len(), 1);
        let group = app.workspace.groups()[0].clone();
        assert_eq!(group.name, "Review");
        for doc in &app.documents[1..] {
            assert_eq!(
                app.workspace.group_of(&doc.state.unit_id).unwrap().id,
                group.id
            );
            let mut rc = RECT::default();
            GetWindowRect(doc.window.0, &mut rc).unwrap();
            assert_eq!((rc.left, rc.top), (42, 53));
        }
        app.set_group_locked(&group.id, true).unwrap();
        assert!(add(&mut app).is_err());
        assert_eq!(app.documents.len(), 3);
        assert_eq!(app.workspace.groups().len(), 1);
        assert!(app.workspace.groups()[0].locked);
    });
}
