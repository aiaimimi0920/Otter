//! Exercise Otter Copy/New Pin against a private station's real clipboard.
//! Separate reader processes have no access to the editable clipboard cache.
use super::*;
use crate::desktop::{self, edit_properties::redaction_output_tests, export, image::Image};
use std::{path::PathBuf, time::Instant};
use windows::Win32::System::{DataExchange::*, Memory::*};

#[test]
#[ignore = "requires a private Win32 station; run explicitly without elevation"]
fn solid_clipboard_keeps_edits_local_and_only_publishes_flat_pixels() {
    private_station(["solidwriter", "solidreader"]);
}

pub(super) unsafe fn child(role: &str, suffix: &str) {
    let _apt = desktop::Apartment::new().unwrap();
    // The station helper validates the GUID and verifies this is not the
    // interactive window station before entering this function.
    let profile = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../.tmp")
        .join(format!("next15-clipboard-{suffix}"));
    if role == "solidwriter" {
        std::fs::create_dir(&profile).unwrap();
    }
    std::env::set_var("OTTER_NATIVE_PROFILE_DIR", &profile);
    let instance = workspace_window_fixture::register();
    let doc = DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
    let mut app = Application::new(instance, doc);
    let doc = &app.documents[0];
    let hwnd = doc.window.0;
    if role == "solidwriter" {
        let c = redaction_output_tests::fixture(true);
        {
            let mut canvas = doc.state.canvas.borrow_mut();
            canvas.replace_image(c.image.unwrap()).unwrap();
            canvas.editor = c.editor;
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
        let png = read_format(RegisterClipboardFormatW(w!("PNG")));
        verify(&export::decode_png(png));
        for format in [8, 17] {
            let bytes = read_format(format);
            verify(&desktop::clipboard_dib::decode_with_cancel(&bytes, || false).unwrap());
        }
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
        verify(&export::decode_png(std::fs::read(path).unwrap()));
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
        verify(new_pin.image.as_ref().unwrap());
    }
}
fn verify(image: &Image) {
    assert_eq!((image.width, image.height), (64, 64));
    for (x, y, expected) in [
        (10, 10, [64, 64, 64, 255]),
        (30, 30, [64, 64, 64, 255]),
        (9, 9, [31, 77, 95, 255]),
    ] {
        let i = (y * 64 + x) * 4;
        assert_eq!(&image.pixels[i..i + 4], expected);
    }
}
unsafe fn read_format(format: u32) -> Vec<u8> {
    assert_ne!(format, 0);
    let handle = HGLOBAL(GetClipboardData(format).unwrap().0);
    let size = GlobalSize(handle);
    assert!((1..=1024 * 1024).contains(&size));
    let p = GlobalLock(handle).cast::<u8>();
    assert!(!p.is_null());
    let data = std::slice::from_raw_parts(p, size).to_vec();
    let _ = GlobalUnlock(handle);
    data
}
