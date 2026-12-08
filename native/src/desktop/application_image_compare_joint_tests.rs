//! Verify the installed A/B Art reaches the standard Application commit and binds the real pair.
use super::*;
use crate::desktop::{loom_result_state::Status, node_menu::art_picker::model::Snapshot};
use std::{io::Read, path::PathBuf, sync::atomic::AtomicBool};

const ART_ID: &str = "neuro.official/image-ab-compare";
#[path = "application_image_compare_foreground.rs"]
mod foreground;

#[test]
#[ignore = "requires a dedicated Loom daemon with the actual signed A/B compare Art"]
fn installed_loom_image_compare_binds_native_wipe() {
    let fixture = PathBuf::from(std::env::var_os("OTTER_IMAGE_COMPARE_INPUT").unwrap());
    assert!(fixture.is_absolute());
    let mut bytes = Vec::new();
    std::fs::File::open(fixture)
        .unwrap()
        .take(4097)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() <= 4096);
    let fixture: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let visible = fixture["foreground"].as_bool().unwrap_or(false);
    let path = |name: &str| {
        let path = PathBuf::from(fixture[name].as_str().unwrap());
        assert!(path.is_absolute());
        path
    };
    let manifest = path("manifest");
    let identity = crate::loom_discovery::Config::from_lookup(|name| {
        (name == "LOOM_MANIFEST_PATH").then(|| manifest.clone().into_os_string())
    })
    .load()
    .unwrap();
    let handshake =
        crate::loom_handshake_exchange::fetch(&identity, &AtomicBool::new(false)).unwrap();
    assert_eq!(handshake.arts().len(), 1, "use an isolated one-Art catalog");
    let art = handshake.capability(0).unwrap();
    assert_eq!(art.id, ART_ID);
    assert_eq!(
        art.image_wipe_outputs(),
        Some(["output", "comparison_image"])
    );
    let _input = crate::desktop::loom_input_job::TEST_SERIAL.lock().unwrap();
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let instance = crate::desktop::workspace_window_fixture::register();
        let a = crate::image_decode::Image::open(&path("input")).unwrap();
        let state = State::new(Some(a), false).unwrap();
        let document = DocumentWindow::create(instance, state, false).unwrap();
        let mut app = Application::new(instance, document);
        app.catalog.borrow_mut().loaded = Some(Rc::new(crate::desktop::capability_job::Loaded {
            identity,
            handshake,
        }));
        let source = &app.documents[0];
        Snapshot::capture(source.window.0, &source.state)
            .request(0, &source.state)
            .unwrap()
            .queue(source.window.0, &source.state)
            .unwrap();
        app.process_art_requests(false).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert_eq!(app.workspace.links()[0].to_port, "input");
        let target = &app.documents[1].state;
        assert!(target.pending_start.borrow().is_some());
        app.start_requested_preparations(false);
        let target = &app.documents[1].state;
        assert!(target.pending_start.borrow().is_none());
        assert!(target.preparation_error.borrow().is_none());
        assert!(app.input_jobs.is_empty() && app.execution_jobs.is_empty());

        let b = crate::image_decode::Image::open(&path("reference")).unwrap();
        app.add_state(State::new(Some(b), false).unwrap(), false)
            .unwrap();
        app.sync_link_menus();
        let doc = &app.documents[1];
        let catalog = doc.state.link_catalog.borrow().clone().unwrap();
        assert!(catalog.queue(doc.window.0, &doc.state, 2, 0, 1).unwrap());
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            app.pending_windows(false).unwrap();
            let state = &app.documents[1].state;
            let results = state.execution_results.borrow();
            let status = results.status();
            assert_ne!(status, Status::Failed, "{:?}", results.error());
            assert!(
                state.preparation_error.borrow().is_none(),
                "{:?}",
                state.preparation_error
            );
            if status == Status::Completed && app.execution_jobs.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "A/B commit: {status:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.executions.is_idle() && app.input_jobs.is_empty());
        let state = &app.documents[1].state;
        let results = state.execution_results.borrow();
        let stamp = results
            .image_wipe_stamp(state)
            .expect("native wipe binding");
        let wipe = results.image_wipe_frames(state, &stamp).unwrap();
        let expected = if visible {
            [
                (360, 236, [161, 52, 235, 255].repeat(360 * 236)),
                (360, 236, [237, 209, 31, 255].repeat(360 * 236)),
            ]
        } else {
            [
                (1, 2, vec![0, 0, 255, 255, 255, 0, 0, 255]),
                (2, 1, vec![0, 128, 0, 128, 0, 0, 0, 0]),
            ]
        };
        for ((port, frame), (width, height, expected)) in ["output", "comparison_image"]
            .into_iter()
            .zip(&wipe)
            .zip(expected)
        {
            let formal = results.image_source(port).expect("formal image port").image;
            assert_eq!((formal.width, formal.height), (width, height), "{port}");
            assert_eq!(&*formal.pixels, &expected, "{port}");
            assert!(frame.pixels.same_storage(&formal.pixels), "{port}");
        }
        drop(results);
        let hwnd = app.documents[1].window.0;
        let verdict = visible.then(|| foreground::observe(&mut app, hwnd, &wipe));
        app.shutdown();
        if let Some(result) = verdict {
            result.unwrap();
            println!("OTTER_IMAGE_COMPARE_FOREGROUND menu=selected left=released right=released frames=reused");
        }
    }
}
