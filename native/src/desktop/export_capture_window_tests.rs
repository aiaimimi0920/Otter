//! The export owner remains disabled, but capture results must reach real pin HWNDs.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

fn fixture() -> crate::image_decode::Image {
    crate::image_decode::Image {
        width: 120,
        height: 80,
        pixels: [40, 80, 120, 255].repeat(120 * 80).into(),
    }
}

// A synchronous DialogBox would block the test at start() forever. Cancel it on
// its own loop so that the regression fails on the missing live export window.
unsafe extern "system" fn cancel_blocking(owner: HWND, _: u32, id: usize, _: u32) {
    let _ = KillTimer(Some(owner), id);
    let popup = GetLastActivePopup(owner);
    if popup != owner {
        let _ = PostMessageW(Some(popup), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

#[test]
fn export_capture_presents_two_pins_before_dialog_closes() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let instance = desktop::workspace_window_fixture::register();
        let initial =
            DocumentWindow::create(instance, State::new(Some(fixture()), false).unwrap(), false)
                .unwrap();
        let mut app = Application::new(instance, initial);
        let owner = app.documents[0].window.0;
        desktop::global_capture::update(&app.documents[0].state, true, |_, _| Ok(())).unwrap();
        for direct in [false, true] {
            let initial_count = app.documents.len();
            let state = &app.documents[0].state;
            let timer = SetTimer(Some(owner), 0x7281, 1000, Some(cancel_blocking));
            assert_ne!(timer, 0);
            if direct {
                let _selector = desktop::file_dialog::Guard::begin(&state.capture_active).unwrap();
                let _dialog = desktop::file_dialog::Guard::begin(&state.file_dialog).unwrap();
                desktop::export_job::capture_dialog(owner, state, fixture()).unwrap();
            } else {
                desktop::export_job::start(owner, state);
            }
            let _ = KillTimer(Some(owner), timer);
            assert!(
                state.modals.export_open(),
                "export must return to the application pump while visible"
            );
            let dialog = GetLastActivePopup(owner);
            assert_ne!(dialog, owner);
            assert!(IsWindowVisible(dialog).as_bool() && !IsWindowEnabled(owner).as_bool());
            SetDlgItemTextW(dialog, 108, windows::core::w!("kept-draft.png")).unwrap();
            for count in initial_count + 1..=initial_count + 2 {
                let state = &app.documents[0].state;
                desktop::global_capture::dispatch_primary_for_test(owner, state, |cmd| {
                    assert_eq!(cmd, desktop::capture_input::DEFAULT);
                    desktop::open_job::start_ordinary_sdr(
                        owner,
                        state,
                        fixture(),
                        POINT { x: 50, y: 80 },
                        None,
                    )
                    .unwrap();
                });
                app.pending_windows(true).unwrap();
                assert_eq!(app.documents.len(), count);
                let pin = app.documents.last().unwrap();
                assert!(
                    pin.state.canvas.borrow().pinned && IsWindowVisible(pin.window.0).as_bool()
                );
                assert!(IsWindowVisible(dialog).as_bool());
                let mut name = [0u16; 64];
                let len = GetDlgItemTextW(dialog, 108, &mut name);
                assert_eq!(
                    String::from_utf16_lossy(&name[..len as usize]),
                    "kept-draft.png"
                );
                assert!(app.documents[0].state.new_pin.borrow().is_none());
            }
            app.dispatch_local_message(&MSG {
                hwnd: dialog,
                message: WM_KEYDOWN,
                wParam: WPARAM(0x1b),
                ..Default::default()
            });
            app.pending_windows(true).unwrap();
            assert!(!app.modals.blocked() && IsWindowEnabled(owner).as_bool());
            assert_eq!(app.documents.len(), initial_count + 2);
            assert!(app.documents[0].state.export.borrow().is_none());
        }
        desktop::global_capture::update(&app.documents[0].state, false, |_, _| Ok(())).unwrap();
    });
}
