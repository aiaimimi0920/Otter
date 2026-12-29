//! A trial-signed compression Art delivers a new file without re-encoding in Otter.
use super::*;
use crate::desktop::{
    capability_job::Loaded, capability_selection::Selection, export_job::art_file,
    loom_result_state::Status,
};
use std::{io::Read, path::PathBuf, sync::atomic::AtomicBool};

#[test]
#[ignore = "requires an isolated Loom with the trial-signed image compression Art"]
fn installed_loom_compression_saves_original_png_and_jpeg() {
    let path = PathBuf::from(std::env::var_os("OTTER_COMPRESSION_INPUT").unwrap());
    assert!(path.is_absolute());
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .unwrap()
        .take(4097)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() <= 4096);
    let fixture: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let manifest = PathBuf::from(fixture["manifest"].as_str().unwrap());
    assert!(manifest.is_absolute());
    let identity = crate::loom_discovery::Config::from_lookup(|name| {
        (name == "LOOM_MANIFEST_PATH").then(|| manifest.clone().into_os_string())
    })
    .load()
    .unwrap();
    let handshake =
        crate::loom_handshake_exchange::fetch(&identity, &AtomicBool::new(false)).unwrap();
    assert_eq!(handshake.arts().len(), 1);
    assert_eq!(
        handshake.capability(0).unwrap().id,
        "neuro.official/custom-1770146354922"
    );
    let catalog = Rc::new(Loaded {
        identity,
        handshake,
    });
    let _input = crate::desktop::loom_input_job::TEST_SERIAL.lock().unwrap();
    let _apartment = Apartment::new().unwrap();
    let instance = unsafe { crate::desktop::workspace_window_fixture::register() };
    let root = path.parent().unwrap();
    for (name, lossless) in [("png", true), ("jpg", false)] {
        unsafe { run_case(instance, root, &catalog, name, lossless) };
    }
}

unsafe fn run_case(
    instance: windows::Win32::Foundation::HINSTANCE,
    root: &std::path::Path,
    catalog: &Rc<Loaded>,
    name: &str,
    lossless: bool,
) {
    let cap = catalog.handshake.capability(0).unwrap();
    let mut parameters = crate::loom_parameter_state::Parameters::new(&cap).unwrap();
    parameters
        .set("lossless", Some(serde_json::json!(lossless)))
        .unwrap();
    parameters
        .set("quality_num", Some(serde_json::json!(70)))
        .unwrap();
    let state = State::new(None, false).unwrap();
    let target = state.unit_id.clone();
    *state.selected_art.borrow_mut() = Some(Selection {
        execution: Default::default(),
        identity: new_unit_id().unwrap(),
        parameters,
        catalog: catalog.clone(),
    });
    let document = DocumentWindow::create(instance, state, false).unwrap();
    let mut app = Application::new(instance, document);
    let original =
        crate::image_decode::Image::open(&root.join(format!("{name}-input.png"))).unwrap();
    let source = State::new(Some(original.clone()), false).unwrap();
    let source_id = source.unit_id.clone();
    let cancel = AtomicBool::new(false);
    // Freeze the same native lossless graph snapshot for an independent direct Loom replay.
    let png = crate::desktop::loom_inline::prepare(
        original.width,
        original.height,
        original.pixels.clone(),
        &source.canvas.borrow().editor,
        &cancel,
    )
    .unwrap()
    .png();
    std::fs::write(root.join(format!("{name}-graph.png")), &*png).unwrap();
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
    assert!(!art_file::available(&doc.state));
    crate::desktop::context_menu::execute(
        doc.window.0,
        &doc.state,
        crate::desktop::execution_start::COMMAND,
    )
    .unwrap();
    app.start_requested_preparations(false);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.pending_windows(false).unwrap();
        let state = &app.documents[0].state;
        let results = state.execution_results.borrow();
        let status = results.status();
        assert_ne!(status, Status::Failed, "{name}: {:?}", results.error());
        assert!(
            state.preparation_error.borrow().is_none(),
            "{:?}",
            state.preparation_error
        );
        if status == Status::Completed && app.execution_jobs.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "compression {name}: {status:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    let state = &app.documents[0].state;
    let menu = crate::desktop::context_menu::build(state).unwrap();
    let tree = crate::native_menu::snapshot(menu.0).unwrap();
    assert_eq!(
        tree[3].children.as_ref().unwrap().last().unwrap().command,
        art_file::COMMAND
    );
    let results = state.execution_results.borrow();
    let output = results.image_source("output").unwrap().image;
    assert_eq!(
        (output.width, output.height),
        (original.width, original.height)
    );
    if lossless {
        assert_eq!(&*output.pixels, &*original.pixels);
    } else {
        assert!(output.pixels.chunks_exact(4).all(|pixel| pixel[3] == 255));
    }
    let file = results
        .encoded_file()
        .expect("compressed bytes in the formal result");
    let path = root.join(format!("actual.{name}"));
    file.save(&path, &cancel).unwrap();
    assert!(file.save(&path, &cancel).is_err());
    drop(results);
    app.shutdown();
}
