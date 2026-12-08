//! Hidden native integration: an installed Art searches a bounded loopback fixture through Loom.
use super::*;
use crate::desktop::{
    capability_selection::Selection, configuration_stamp::Stamp, execution_start, loom_result_state,
};
use std::sync::atomic::AtomicBool;

const ID: &str = "neuro.official/custom-image-search";

#[test]
#[ignore = "requires the isolated Loom sample Art install smoke and its Brave-compatible fixture"]
fn installed_loom_image_search_keeps_selected_formal_image() {
    let root = std::env::current_dir().unwrap();
    let manifest = root.join("discovery").join("loom.json");
    let identity = crate::loom_discovery::Config::from_lookup(|name| {
        (name == "LOOM_MANIFEST_PATH").then(|| manifest.clone().into_os_string())
    })
    .load()
    .unwrap();
    let handshake =
        crate::loom_handshake_exchange::fetch(&identity, &AtomicBool::new(false)).unwrap();
    let capability = handshake
        .arts()
        .iter()
        .filter_map(crate::loom_capability::Capability::new)
        .find(|art| art.id == ID)
        .expect("installed Image Search in the real Loom catalog");
    assert!(capability.supports_candidate_selection());
    let mut parameters = crate::loom_parameter_state::Parameters::new(&capability).unwrap();
    parameters
        .set("query", Some("loom package smoke".into()))
        .unwrap();

    let _input = crate::desktop::loom_input_job::TEST_SERIAL.lock().unwrap();
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let instance = crate::desktop::workspace_window_fixture::register();
        let state = State::new(None, false).unwrap();
        *state.selected_art.borrow_mut() = Some(Selection {
            execution: Default::default(),
            identity: new_unit_id().unwrap(),
            parameters,
            catalog: Rc::new(crate::desktop::capability_job::Loaded {
                identity,
                handshake,
            }),
        });
        let document = DocumentWindow::create(instance, state, false).unwrap();
        let mut app = Application::new(instance, document);
        let doc = &app.documents[0];
        execution_start::request(doc.window.0, &doc.state).unwrap();
        wait_for_run(&mut app, loom_result_state::Status::Completed);

        let first = &app.documents[0].state;
        let (candidate_a, candidate_b, initial) = {
            let results = first.execution_results.borrow();
            assert_pixels(&results, 1, &[0, 0, 255, 255]);
            let candidates = results.candidate_view(&Stamp::capture(first)).unwrap();
            assert_eq!(candidates.items.len(), 2);
            assert_eq!(candidates.selected, Some(0));
            (
                candidates.selection_id(0).unwrap().clone(),
                candidates.selection_id(1).unwrap().clone(),
                results.output_stamp(),
            )
        };
        assert_ne!(candidate_a.as_str(), candidate_b.as_str());

        let doc = &app.documents[0];
        assert!(
            execution_start::request_candidate(doc.window.0, &doc.state, candidate_b.clone())
                .unwrap()
        );
        wait_for_run(&mut app, loom_result_state::Status::Completed);
        let second = &app.documents[0].state;
        let selected = {
            let results = second.execution_results.borrow();
            assert!(!initial.matches(&results));
            assert_pixels(&results, 2, &[96, 64, 32, 128, 96, 64, 32, 128]);
            let candidates = results.candidate_view(&Stamp::capture(second)).unwrap();
            assert_eq!(candidates.items.len(), 2);
            assert_eq!(candidates.selected, Some(0));
            assert_eq!(candidates.selection_id(0), Some(&candidate_b));
            assert_eq!(candidates.selection_id(1), Some(&candidate_a));
            results.output_stamp()
        };

        let doc = &app.documents[0];
        assert!(execution_start::request_candidate(doc.window.0, &doc.state, candidate_b).unwrap());
        wait_for_run(&mut app, loom_result_state::Status::Failed);
        let results = app.documents[0].state.execution_results.borrow();
        // The Application intentionally localizes remote failures without exposing provider text.
        // The sibling Loom-only smoke asserts the specific stale-candidate reason.
        assert_eq!(
            results.error(),
            Some(crate::ui_text::text("app-execution-failed"))
        );
        assert!(selected.matches(&results), "failure published a new output");
        assert_pixels(&results, 2, &[96, 64, 32, 128, 96, 64, 32, 128]);
        drop(results);
        app.shutdown();
    }
}

fn assert_pixels(results: &loom_result_state::Results, width: u32, pixels: &[u8]) {
    let image = results.image_source("output").expect("formal image").image;
    assert_eq!((image.width, image.height), (width, 1));
    assert_eq!(&*image.pixels, pixels);
}

pub(super) unsafe fn wait_for_run(app: &mut Application, expected: loom_result_state::Status) {
    use loom_result_state::Status;
    app.start_requested_preparations(false);
    let deadline = Instant::now() + Duration::from_secs(18);
    loop {
        app.pending_windows(false).unwrap();
        let state = &app.documents[0].state;
        let prep = state.preparation_error.borrow();
        assert!(prep.is_none(), "{prep:?}");
        let results = state.execution_results.borrow();
        let status = results.status();
        if matches!(
            status,
            Status::Completed | Status::Failed | Status::Cancelled
        ) && app.input_jobs.is_empty()
            && app.execution_jobs.is_empty()
            && app.executions.is_idle()
            && state.pending_preparation.borrow().is_none()
            && state.pending_execution.borrow().is_none()
        {
            assert_eq!(status, expected, "{:?}", results.error());
            return;
        }
        assert!(Instant::now() < deadline, "Loom Art: {status:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}
