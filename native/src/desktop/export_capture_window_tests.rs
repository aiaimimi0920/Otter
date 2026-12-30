//! Modeless exports keep the owner interactive while new pins reach the application pump.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

fn fixture() -> crate::image_decode::Image {
    crate::image_decode::Image {
        width: 120,
        height: 80,
        pixels: [40, 80, 120, 255].repeat(120 * 80).into(),
    }
}

#[test]
fn ordinary_capture_paints_before_building_hidden_edit_controls() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use desktop::composition::CaptureWarmup;
        use std::time::Instant;
        use windows::Win32::{
            Graphics::Gdi::{InvalidateRect, UpdateWindow},
            UI::Input::KeyboardAndMouse::VK_F4,
        };
        let _apt = desktop::Apartment::new().unwrap();
        let instance = desktop::workspace_window_fixture::register();
        let initial =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(instance, initial);
        let diagnostics = std::env::var_os("OTTER_NATIVE_SMOKE_TIMING").as_deref()
            == Some(std::ffi::OsStr::new("1"));
        // CI holds the driver indefinitely to prove publication never waits.
        // Opt-in timings exercise a real cold start followed by repeated pins.
        let stalled = (!diagnostics).then(CaptureWarmup::stalled);
        for index in 1..=if diagnostics { 6 } else { 1 } {
            let src = &app.documents[0];
            let image = crate::image_decode::Image {
                width: 960,
                height: 540,
                pixels: [40, 80, 120, 255].repeat(960 * 540).into(),
            };
            if diagnostics {
                let start = Instant::now();
                let screen = RECT {
                    left: 0,
                    top: 0,
                    right: 960,
                    bottom: 540,
                };
                let info = crate::capture_target::Target::resolve(screen)
                    .ok()
                    .and_then(|t| crate::capture_display::query(t.monitor()).ok());
                eprintln!(
                    "probe_us={} hdr={:?}",
                    start.elapsed().as_micros(),
                    info.map(|i| i.hdr_enabled)
                );
            }
            let start = Instant::now();
            desktop::open_job::start_ordinary_sdr(
                src.window.0,
                &src.state,
                image.clone(),
                POINT { x: 0, y: 0 },
                None,
            )
            .unwrap();
            let prepared = start.elapsed();
            app.pending_windows(true).unwrap();
            let painted = start.elapsed();
            assert_eq!(app.documents.len(), index + 1);
            let pin = &app.documents[index];
            assert!(IsWindowVisible(pin.window.0).as_bool());
            assert!(pin.state.canvas.borrow().has_target());
            assert!(pin.state.priority_watcher.borrow().is_some());
            assert!(!neuro_mini_ui::ready(pin.panel.0));
            if diagnostics {
                eprintln!(
                    "capture-pin index={index} prepare_us={} show_and_paint_us={} total_us={} software={}",
                    prepared.as_micros(), (painted-prepared).as_micros(), painted.as_micros(),
                    pin.state.canvas.borrow().software_selected()
                );
            }
            assert!(pin.state.error.borrow().is_none());
            assert!(pin
                .state
                .canvas
                .borrow()
                .image
                .as_ref()
                .unwrap()
                .pixels
                .same_storage(&image.pixels));
            assert!(!IsWindowVisible(pin.panel.0).as_bool());
        }
        let pin = &app.documents[1];
        if let Some(stalled) = stalled {
            assert!(pin.state.canvas.borrow().software_selected());
            let first = pin.state.canvas.borrow().input_surface().unwrap();
            stalled.fail_for_test();
            drop(stalled);
            InvalidateRect(Some(pin.window.0), None, false)
                .ok()
                .unwrap();
            UpdateWindow(pin.window.0).ok().unwrap();
            assert!(CaptureWarmup::current().is_none());
            assert!(std::rc::Rc::ptr_eq(
                &first,
                &pin.state.canvas.borrow().input_surface().unwrap()
            ));
            assert!(pin.state.error.borrow().is_none());
        }
        let host = pin.window.0;
        let panel = pin.panel.0;
        for showing in [true, false] {
            app.dispatch_local_message(&MSG {
                hwnd: host,
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_F4.0 as usize),
                ..Default::default()
            });
            assert_eq!(IsWindowVisible(panel).as_bool(), showing);
            assert!(neuro_mini_ui::ready(panel));
            assert!(GetDlgItem(Some(panel), desktop::pixel_ruler_hud::TOGGLE as i32).is_ok());
        }
    });
}

#[test]
fn pin_mirror_keeps_one_history_entry_and_a_folded_shelf() {
    use desktop::quick_access_dock as dock;
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            unsafe { dock::shutdown() };
        }
    }
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let _reset = Reset;
        let instance = desktop::workspace_window_fixture::register();
        let initial =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(instance, initial);
        let prefs = otter_core::wave3_prefs::QuickAccessPrefs {
            mirror_captures: true,
            ..Default::default()
        };
        app.quick_access_prefs.set(prefs);
        dock::apply_prefs(prefs);
        let src = &app.documents[0];
        desktop::open_job::start_ordinary_sdr(
            src.window.0,
            &src.state,
            fixture(),
            POINT::default(),
            None,
        )
        .unwrap();
        app.pending_windows(true).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert!(IsWindowVisible(app.documents[1].window.0).as_bool());
        assert_eq!(app.test_quick_access_state().2, 1);
        let (cards, ear, expanded, _, count, recycled) = dock::test_snapshot();
        assert_eq!((count, recycled), (1, 0));
        assert!(cards.is_empty() && !expanded && IsWindowVisible(ear).as_bool());
    });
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
            assert!(IsWindowVisible(dialog).as_bool() && IsWindowEnabled(owner).as_bool());
            assert!(!state.modals.blocked());
            // Inspect the very first frame, before pumping any deferred DPI or timer messages.
            let rect = |h| {
                let mut r = windows::Win32::Foundation::RECT::default();
                GetWindowRect(h, &mut r).unwrap();
                r
            };
            let outer = rect(dialog);
            let [png, file, dir, browse, preview, save] = [101, 108, 107, 106, 310, 1].map(|id| {
                let child = GetDlgItem(Some(dialog), id).unwrap();
                assert!(IsWindowVisible(child).as_bool());
                let r = rect(child);
                assert!(
                    r.left >= outer.left
                        && r.right <= outer.right
                        && r.top >= outer.top
                        && r.bottom <= outer.bottom,
                    "{id}: {r:?} outside {outer:?}"
                );
                r
            });
            assert!(png.bottom <= file.top && file.bottom <= dir.top && dir.bottom <= save.top);
            assert!(
                dir.right <= browse.left
                    && browse.right <= preview.left
                    && preview.bottom <= save.top
            );
            assert_eq!(dir.top, browse.top);
            let mut alpha = 0;
            GetLayeredWindowAttributes(dialog, None, Some(&mut alpha), None).unwrap();
            assert_eq!(alpha, 255);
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
                assert!(IsWindowEnabled(pin.window.0).as_bool() && !pin.state.modals.blocked());
                for doc in [&app.documents[0], pin] {
                    SendMessageW(
                        doc.window.0,
                        WM_CONTEXTMENU,
                        None,
                        Some(windows::Win32::Foundation::LPARAM(40 | (60 << 16))),
                    );
                    let pending = app
                        .frozen_library
                        .borrow_mut()
                        .menu
                        .take()
                        .expect("right-click on either document queues its menu");
                    assert!(pending.origin == doc.state.unit_id);
                }
                // A second pin owns its own draft; closing it must not unregister the first.
                desktop::export_job::start(pin.window.0, &pin.state);
                let other = GetLastActivePopup(pin.window.0);
                assert_ne!(other, pin.window.0);
                assert_ne!(other, dialog);
                assert!(
                    IsWindowVisible(other).as_bool() && IsWindowEnabled(pin.window.0).as_bool()
                );
                app.dispatch_local_message(&MSG {
                    hwnd: other,
                    message: WM_KEYDOWN,
                    wParam: WPARAM(0x1b),
                    ..Default::default()
                });
                assert!(!IsWindow(Some(other)).as_bool());
                assert!(app.modals.export_open() && !app.modals.blocked());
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
