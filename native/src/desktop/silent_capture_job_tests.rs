//! Prove silent publication authority, shell path admission and localized messages.
use super::*;
use crate::desktop::{
    document_window::DocumentWindow,
    silent_capture_toast::{self, Tone},
    silent_ocr_job, silent_quick_save, workspace_window_fixture, Apartment, State,
};
use std::{fs, path::Path};

struct Cleanup;

impl Drop for Cleanup {
    fn drop(&mut self) {
        silent_ocr_job::shutdown();
        silent_quick_save::shutdown();
        unsafe { silent_capture_toast::shutdown() };
    }
}

#[test]
fn newest_request_retires_both_workers_and_stale_results_cannot_publish() {
    workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let _cleanup = Cleanup;
        let doc = DocumentWindow::create(
            workspace_window_fixture::register(),
            State::new(None, false).unwrap(),
            false,
        )
        .unwrap();
        let hwnd = doc.window.0;
        let (mut ocr, mut save) = (Jobs::new(), Jobs::new());
        let first = supersede();
        let (cancelled, finished) = std::sync::mpsc::channel();
        let (release, proceed) = std::sync::mpsc::channel();
        ocr.start(hwnd, first, 100, "ocr-fixture", move |stop| {
            proceed.recv().unwrap();
            cancelled.send(stop.cancel.load(Ordering::Acquire)).unwrap();
            Ok("late OCR result")
        })
        .unwrap();

        let second = supersede();
        ocr.retire(None, 100);
        release.send(()).unwrap();
        assert!(finished
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap());
        assert!(!first.current());
        assert!(ocr.take_result(hwnd, 100).is_none());
        assert!(ocr
            .start(hwnd, first, 100, "stale admission", |_| Ok("unexpected"))
            .is_err());
        save.start(hwnd, second, 101, "save-fixture", |_| Ok(42_u8))
            .unwrap();
        wait_finished(|| save.pending());

        let third = supersede();
        assert!(
            save.take_result(hwnd, 101).is_none(),
            "finished but unpublished result must be stale"
        );
        save.start(hwnd, third, 101, "save-fixture", |_| Ok(43_u8))
            .unwrap();
        wait_finished(|| save.pending());
        let (ticket, result) = save.take_result(hwnd, 101).unwrap();
        assert!(ticket.current());
        assert_eq!(result.unwrap(), 43);
        assert!(save.take_result(hwnd, 101).is_none());
        let mut export = Jobs::independent();
        export
            .start(hwnd, third, 102, "export-fixture", |_| Ok(44_u8))
            .unwrap();
        supersede();
        wait_finished(|| export.pending());
        assert_eq!(export.take_result(hwnd, 102).unwrap().1.unwrap(), 44);
        for worker in ocr.drain() {
            worker.join().unwrap().unwrap();
        }
    });
}

#[test]
fn new_silent_request_releases_offline_image_and_rejects_posted_pin() {
    workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let _cleanup = Cleanup;
        let doc = DocumentWindow::create(
            workspace_window_fixture::register(),
            State::new(None, false).unwrap(),
            false,
        )
        .unwrap();
        let image = crate::desktop::image::Image {
            width: 1,
            height: 1,
            pixels: vec![0; 4].into(),
        };
        let weak = image.pixels.downgrade();
        silent_ocr_job::start(doc.window.0, &doc.state, image, POINT { x: -40, y: -70 });
        silent_ocr_job::test_wait_finished();
        silent_ocr_job::poll(doc.window.0, &doc.state);
        assert_eq!(silent_capture_toast::test_snapshot().1, Tone::Warning);
        let previous = Ticket::get();
        assert!(weak.upgrade().is_some());
        supersede();
        assert!(weak.upgrade().is_none());
        assert!(silent_capture_toast::dispatch(
            doc.window.0,
            &doc.state,
            silent_capture_toast::PIN_REQUEST,
            WPARAM(previous.0),
        ));
        assert!(doc.state.new_pin.borrow().is_none());
    });
}

#[test]
fn shell_only_accepts_direct_regular_files_and_normalizes_extended_paths() {
    for (input, plain) in [
        (
            r"\\?\C:\profile\saved\截图.png",
            r"C:\profile\saved\截图.png",
        ),
        (r"\\?\UNC\server\share\截图.png", r"\\server\share\截图.png"),
        (r"C:\saved\file.png", r"C:\saved\file.png"),
    ] {
        assert_eq!(
            silent_quick_save::shell_display_path(Path::new(input)),
            Path::new(plain).as_os_str()
        );
    }
    let guid = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("otter-silent-locate-{guid:?}"));
    let saved = root.join("saved");
    let file = saved.join("shot.png");
    let outside = root.join("outside.png");
    fs::create_dir_all(&saved).unwrap();
    fs::write(&file, b"fixture").unwrap();
    fs::write(&outside, b"outside").unwrap();
    let checked = silent_quick_save::checked_saved_file(&saved, &file);
    let rejected = [&saved, &outside, &saved.join("missing.png")]
        .map(|path| silent_quick_save::checked_saved_file(&saved, path).is_err());
    fs::remove_file(file).unwrap();
    fs::remove_file(outside).unwrap();
    fs::remove_dir(saved).unwrap();
    fs::remove_dir(root).unwrap();
    assert!(checked.is_ok());
    assert_eq!(rejected, [true; 3]);
}

#[test]
fn silent_capture_catalogs_render_both_languages_and_arguments() {
    use crate::ui_text::{self, DisplayLanguage::*};
    for key in [
        "tray-silent-ocr",
        "capture-badge-silent-ocr",
        "capture-badge-quick-save",
        "toast-ocr-loading",
        "toast-ocr-empty",
        "toast-ocr-offline",
        "toast-ocr-failed",
        "toast-action-to-pin",
        "toast-action-locate",
        "toast-save-failed",
    ] {
        let [en, zh] = [English, SimplifiedChinese].map(|lang| ui_text::text_for(lang, key));
        assert!(
            !en.is_empty() && en != key && zh != key && zh != en,
            "{key}"
        );
    }
    for lang in [English, SimplifiedChinese] {
        for (key, argument, value) in [
            ("toast-ocr-copied", "count", "37"),
            ("toast-save-done", "name", "Otter_test.png"),
        ] {
            assert!(ui_text::format_for(lang, key, &[(argument, value.into())]).contains(value));
        }
    }
}
