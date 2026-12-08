//! Hidden Otter receives a cutout from Loom Cloud API and preserves it on provider rejection.
use super::*;
use crate::desktop::{
    capability_job::Loaded, capability_selection::Selection, execution_start,
    loom_result_state::Status,
};
use std::{path::PathBuf, sync::atomic::AtomicBool};

#[test]
#[ignore = "requires an isolated Loom and its loopback cutout provider"]
fn installed_loom_background_removal_commits_transparent_png() {
    let root = PathBuf::from(std::env::var_os("OTTER_BACKGROUND_REMOVAL_ROOT").unwrap());
    assert!(root.is_absolute());
    let manifest = root.join("discovery/loom.json");
    let identity = crate::loom_discovery::Config::from_lookup(|name| {
        (name == "LOOM_MANIFEST_PATH").then(|| manifest.clone().into_os_string())
    })
    .load()
    .unwrap();
    let handshake =
        crate::loom_handshake_exchange::fetch(&identity, &AtomicBool::new(false)).unwrap();
    let capability = handshake
        .capability(0)
        .filter(|art| art.id == "neuro.official/custom-remove-bg-cloud")
        .expect("installed background removal Art in the Loom catalog");
    assert_eq!(handshake.arts().len(), 1);
    let parameters = crate::loom_parameter_state::Parameters::new(&capability).unwrap();
    let _input = crate::desktop::loom_input_job::TEST_SERIAL.lock().unwrap();
    let _apartment = Apartment::new().unwrap();
    let source_image = crate::image_decode::Image::open(&root.join("input.png")).unwrap();
    let cutout = crate::image_decode::Image::open(&root.join("cutout.png")).unwrap();
    unsafe {
        let instance = crate::desktop::workspace_window_fixture::register();
        let state = State::new(None, false).unwrap();
        let target = state.unit_id.clone();
        *state.selected_art.borrow_mut() = Some(Selection {
            execution: Default::default(),
            identity: new_unit_id().unwrap(),
            parameters,
            catalog: Rc::new(Loaded {
                identity,
                handshake,
            }),
        });
        let document = DocumentWindow::create(instance, state, false).unwrap();
        let mut app = Application::new(instance, document);
        let source = State::new(Some(source_image.clone()), false).unwrap();
        let source_id = source.unit_id.clone();
        app.add_state(source, false).unwrap();
        app.workspace
            .connect(crate::workspace::Link {
                id: new_unit_id().unwrap(),
                from_unit: source_id,
                from_port: "output_image".into(),
                to_unit: target,
                to_port: "input".into(),
            })
            .unwrap();

        let doc = &app.documents[0];
        execution_start::request(doc.window.0, &doc.state).unwrap();
        super::image_search::wait_for_run(&mut app, Status::Completed);
        let uploaded = crate::image_decode::Image::open(&root.join("provider-input.png")).unwrap();
        assert_eq!((uploaded.width, uploaded.height), (3, 1));
        assert_eq!(&*uploaded.pixels, &*source_image.pixels);
        let committed = {
            let results = app.documents[0].state.execution_results.borrow();
            let output = results.image_source("output").unwrap().image;
            assert_eq!((output.width, output.height), (3, 1));
            assert_eq!(&*output.pixels, &*cutout.pixels);
            assert_eq!(
                output
                    .pixels
                    .chunks_exact(4)
                    .map(|rgba| rgba[3])
                    .collect::<Vec<_>>(),
                [0, 117, 255]
            );
            results.output_stamp()
        };

        let doc = &app.documents[0];
        execution_start::request(doc.window.0, &doc.state).unwrap();
        super::image_search::wait_for_run(&mut app, Status::Failed);
        let results = app.documents[0].state.execution_results.borrow();
        assert_eq!(
            results.error(),
            Some(crate::ui_text::text("app-execution-failed"))
        );
        assert!(committed.matches(&results));
        assert_eq!(
            &*results.image_source("output").unwrap().image.pixels,
            &*cutout.pixels
        );
        drop(results);
        app.shutdown();
    }
}
