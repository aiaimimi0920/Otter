//! Exercise Otter Copy/New Pin against a private station's real clipboard.
//! Separate reader processes have no access to the editable clipboard cache.
use super::*;
use crate::desktop::{
    self,
    application::paste_smoke::system::oracle::{self, Sample},
    edit_properties::redaction_output_tests,
    export,
};
use std::{path::PathBuf, time::Instant};
use windows::Win32::System::DataExchange::*;

#[test]
#[ignore = "requires a private Win32 station; run explicitly without elevation"]
fn solid_clipboard_keeps_edits_local_and_only_publishes_flat_pixels() {
    private_station([
        "baselinewriter",
        "baselinereader",
        "solidwriter",
        "solidreader",
    ]);
}

pub(super) unsafe fn child(role: &str, suffix: &str) {
    let _apt = desktop::Apartment::new().unwrap();
    // The station helper validates the GUID and verifies this is not the
    // interactive window station before entering this function.
    let profile = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../.tmp")
        .join(format!("next15-clipboard-{suffix}"));
    let baseline = role.starts_with("baseline");
    let writer = role.ends_with("writer");
    let expected = if baseline { Sample::A } else { Sample::B };
    if role == "baselinewriter" {
        std::fs::create_dir(&profile).unwrap();
    }
    std::env::set_var("OTTER_NATIVE_PROFILE_DIR", &profile);
    let instance = workspace_window_fixture::register();
    let doc = DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
    let mut app = Application::new(instance, doc);
    let doc = &app.documents[0];
    let hwnd = doc.window.0;
    if writer {
        {
            let mut canvas = doc.state.canvas.borrow_mut();
            if baseline {
                canvas.replace_image(expected.image().unwrap()).unwrap();
            } else {
                let c = redaction_output_tests::fixture(true);
                canvas.replace_image(c.image.unwrap()).unwrap();
                canvas.editor = c.editor;
            }
            canvas.pinned = true;
        }
        desktop::copy_job::start(hwnd, &doc.state);
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let done = doc
                .state
                .copy_job
                .borrow()
                .as_ref()
                .expect("Copy must admit a worker")
                .is_finished();
            if done {
                break;
            }
            assert!(Instant::now() < deadline, "Copy worker timeout");
            std::thread::yield_now();
        }
        desktop::copy_job::poll(hwnd, &doc.state);
    } else {
        struct Close;
        impl Drop for Close {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseClipboard();
                }
            }
        }
        OpenClipboard(Some(hwnd)).unwrap();
        let _guard = Close;
        oracle::verify_locked(expected).unwrap();
        let bytes = oracle::read_locked(8).unwrap();
        expected
            .verify(&desktop::clipboard_dib::decode_with_cancel(&bytes, || false).unwrap())
            .unwrap();
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
        let drop = HDROP(GetClipboardData(15).unwrap().0);
        assert_eq!(DragQueryFileW(drop, u32::MAX, None), 1);
        let len = DragQueryFileW(drop, 0, None) as usize;
        assert!((1..32768).contains(&len));
        let mut path = vec![0u16; len + 1];
        assert_eq!(DragQueryFileW(drop, 0, Some(&mut path)), len as u32);
        let path = PathBuf::from(String::from_utf16(&path[..len]).unwrap())
            .canonicalize()
            .unwrap();
        assert!(path.starts_with(profile.canonicalize().unwrap()));
        expected
            .verify(&export::decode_png(std::fs::read(path).unwrap()))
            .unwrap();
    }
    if baseline {
        return;
    }
    let snapshot = paste_input::read_image(hwnd, &doc.state, true).unwrap();
    assert!(if role == "solidwriter" {
        matches!(snapshot, paste_input::Snapshot::Editable(_))
    } else {
        matches!(snapshot, paste_input::Snapshot::Png(_))
    });
    paste_input::deliver_at(hwnd, &doc.state, snapshot, true, POINT::default()).unwrap();
    open_job::finish(hwnd, &doc.state, true);
    app.pending_windows(false).unwrap();
    assert_eq!(app.documents.len(), 2);
    let mut new_pin = app.documents[1].state.canvas.borrow_mut();
    if role == "solidwriter" {
        assert_eq!(new_pin.editor.elements().len(), 1);
        assert!(new_pin.editor.elements()[0].solid_mask.is_some());
        assert!(new_pin
            .editor
            .translate(0, crate::viewport::Point { x: 1., y: 2. })
            .unwrap());
        assert!(new_pin.editor.undo());
    } else {
        assert!(new_pin.editor.elements().is_empty());
        expected.verify(new_pin.image.as_ref().unwrap()).unwrap();
    }
}
#[test]
fn offline_solid_writer_formats_match_the_independent_reader_pixel_map() {
    let _apt = desktop::Apartment::new().unwrap();
    let c = redaction_output_tests::fixture(true);
    let p = export::style::Snapshot::default()
        .clipboard(c.image.as_ref().unwrap(), &c.editor, 1.)
        .unwrap();
    oracle::pair(Sample::B, &p.png, &p.dibv5).unwrap();
}
