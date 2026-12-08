//! Hidden native pins exercise the same queued link transaction as the picker.
use super::Application;
use crate::{
    desktop::{self, node_menu::art_picker::tests as fixture, Apartment, State},
    graph_execution_config::Trigger,
};

#[test]
fn wiring_an_image_wipe_respects_auto_run_and_source_notification_settings() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        // Include a non-wipe target and each independent opt-out.
        for (wipe, listen, driven, notify) in [
            (true, true, true, true),
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
        ] {
            let (instance, a) = fixture::document();
            let mut app = Application::new(instance, a);
            let catalog = fixture::catalog(|raw| {
                let art = &mut raw["capabilities"]["artDefinitions"][0];
                art["inputs"] = serde_json::json!([
                    {"name":"input","type":"image"}, {"name":"reference","type":"image"}
                ]);
                art["outputs"] = serde_json::json!([
                    {"name":"output","type":"image"}, {"name":"comparison_image","type":"image"}
                ]);
                if wipe {
                    art["metadata"] = serde_json::json!({"capabilities":{
                        "preview":"image-wipe", "imageWipeOutputs":["output","comparison_image"]
                    }});
                }
            });
            let source = app.documents[0].state.unit_id.clone();
            let source = super::super::add_art::source::Source::capture(&app, &source).unwrap();
            app.create_backend_art(&source, catalog, 0, |_| true)
                .unwrap();
            let target = &app.documents[1].state;
            target.pending_start.borrow_mut().take();
            {
                let mut selected = target.selected_art.borrow_mut();
                let execution = &mut selected.as_mut().unwrap().execution;
                execution.listen_upstream = listen;
                execution.upstream_driven = driven;
            }
            let image = app.documents[0].state.canvas.borrow().image.clone();
            let b = State::new(image, false).unwrap();
            let mut settings = b.node_settings.get();
            settings.notify_downstream = notify;
            b.node_settings.set(settings);
            app.add_state(b, false).unwrap();

            app.sync_link_menus();
            let child = &app.documents[1];
            let catalog = child.state.link_catalog.borrow().clone().unwrap();
            assert!(catalog
                .queue(child.window.0, &child.state, 2, 0, 1)
                .unwrap());
            app.pending_link_changes();

            assert_eq!(app.workspace.links().len(), 2);
            assert_eq!(app.workspace.links()[1].to_port, "reference");
            let child = &app.documents[1];
            let trigger = || {
                child
                    .state
                    .pending_start
                    .borrow()
                    .as_ref()
                    .map(|job| job.trigger)
            };
            assert_eq!(
                trigger(),
                (wipe && listen && driven && notify).then_some(Trigger::Upstream),
                "wipe={wipe}, listen={listen}, driven={driven}, notify={notify}"
            );
            if trigger().is_none() {
                desktop::context_menu::execute(
                    child.window.0,
                    &child.state,
                    desktop::execution_start::COMMAND,
                )
                .unwrap();
                assert_eq!(trigger(), Some(Trigger::Manual));
            }
            app.shutdown();
        }
    }
}
