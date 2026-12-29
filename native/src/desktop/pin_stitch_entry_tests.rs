//! Drive the actual multi-selection command and its owned modal on the fixture desktop.
use super::*;
use std::{cell::RefCell, path::PathBuf};
thread_local! {
    static INPUT: RefCell<Option<(PathBuf,usize)>> = const {RefCell::new(None)};
    static PAIR_OK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
unsafe extern "system" fn drive(owner: HWND, _: u32, _: usize, _: u32) {
    unsafe extern "system" fn visit(hwnd: HWND, owner: LPARAM) -> windows::core::BOOL {
        if GetWindow(hwnd, GW_OWNER).ok().map(|w| w.0 as isize) != Some(owner.0)
            || !IsWindowVisible(hwnd).as_bool()
            || GetDlgItem(Some(hwnd), 13).is_err()
        {
            return true.into();
        }
        if let Some((path, command)) = INPUT.take() {
            SendDlgItemMessageW(hwnd, 6, BM_CLICK, WPARAM(0), LPARAM(0));
            let _ = SetDlgItemTextW(hwnd, 7, &HSTRING::from("5"));
            let _ = SetDlgItemTextW(hwnd, 9, &HSTRING::from(path.to_string_lossy().as_ref()));
            if command == 2 {
                // Do not unwind through the window enumeration callback.
                PAIR_OK.set(
                    std::panic::catch_unwind(|| {
                        crate::desktop::modal_bitmap_fixture::dialog_pair(hwnd, "pin-stitch");
                    })
                    .is_ok(),
                );
            }
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(command), LPARAM(0));
        }
        false.into()
    }
    let _ = EnumThreadWindows(
        windows::Win32::System::Threading::GetCurrentThreadId(),
        Some(visit),
        LPARAM(owner.0 as isize),
    );
}
#[test]
fn configured_stitch_cancel_export_and_collision_preserve_both_sources() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        *app.documents[1].state.canvas.borrow_mut() =
            crate::desktop::edit_properties::redaction_output_tests::fixture(true);
        app.sync_workspace_chrome(true);
        for i in [1, 2] {
            app.chrome.select_for_test(app.documents[i].window.0)
        }
        let id = app.documents[1].state.unit_id.clone();
        let owner = app.documents[1].window.0;
        let originals = [1, 2].map(|i| {
            let doc = &app.documents[i];
            (
                doc.state.unit_id.clone(),
                doc.window.0,
                doc.state.canvas.borrow().editor.document_stamp(),
            )
        });
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../.tmp")
            .join(format!(
                "stitch-{:?}.png",
                windows::Win32::System::Com::CoCreateGuid().unwrap()
            ));
        let snap = menu::Snapshot::capture(&app, &id);
        let m = crate::desktop::context_menu::Menu(CreatePopupMenu().unwrap());
        snap.append_stitch(m.0).unwrap();
        assert_ne!(
            GetMenuState(m.0, (stitch::BASE + 3) as u32, MF_BYCOMMAND),
            u32::MAX
        );
        let mut saved = Vec::new();
        for (command, collision) in [(2, false), (13, false), (13, true)] {
            INPUT.set(Some((path.clone(), command)));
            let timer = SetTimer(Some(owner), 0x5343, 20, Some(drive));
            assert_ne!(timer, 0);
            assert!(snap.execute(&mut app, &id, stitch::BASE + 3).unwrap());
            KillTimer(Some(owner), timer).unwrap();
            assert!(INPUT.take().is_none());
            if command == 2 {
                assert!(PAIR_OK.take());
            }
            assert_eq!(app.documents.len(), 4);
            for (i, (id, hwnd, stamp)) in [1, 2].into_iter().zip(&originals) {
                let doc = &app.documents[i];
                assert_eq!(&doc.state.unit_id, id, "source {i}");
                assert_eq!(&doc.window.0, hwnd, "source {i}");
                assert!(
                    stamp.matches(&doc.state.canvas.borrow().editor),
                    "source {i}"
                );
                assert!(doc.state.new_pin.take().is_none() && doc.state.open_job.take().is_none());
            }
            let state = &app.documents[1].state;
            let job = state.export.borrow_mut().take();
            if command == 2 {
                assert!(job.is_none() && !path.exists());
                continue;
            }
            let result = job.unwrap().complete();
            let _ = KillTimer(Some(owner), crate::desktop::export_job::EXPORT_TIMER);
            let bytes = std::fs::read(&path).unwrap();
            if collision {
                assert!(result.is_err());
                assert_eq!(bytes, saved);
            } else {
                result.unwrap();
                let image = crate::desktop::export::decode_png(bytes.clone());
                assert_eq!((image.width, image.height), (133, 64));
                for (x, y, p) in [
                    (16, 16, [64, 64, 64, 255]),
                    (65, 0, [0; 4]),
                    (132, 63, [255; 4]),
                ] {
                    let i = (y * 133 + x) * 4;
                    assert_eq!(&image.pixels[i..i + 4], &p);
                }
                saved = bytes;
            }
        }
        std::fs::remove_file(path).unwrap();
        app.shutdown();
    })
}
