//! Desktop UI & resilience regressions for Item 8:
//! Follow-cursor shrink/guide/Alt+F lock, WDA_EXCLUDEFROMCAPTURE webcam preview
//! 4-corner snap + wheel S/M/L, and graceful mid-recording camera unplug.
use super::*;
use crate::desktop::{
    record_entry::recording_worker::compose::{current_webcam, FrameCompositor},
    workspace_window_fixture::with_private_input_desktop,
    Window,
};
use otter_core::record_burnin_model::BurninSnapshot;
use otter_core::record_webcam_pip::{PipCorner, PipSize};
use otter_media::record_webcam_convert::{convert_square, WebcamPixelFormat};
use otter_runtime::record_session::Session;
use std::cell::Cell;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

unsafe fn test_owner() -> Window {
    Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("follow webcam fixture"),
            WS_POPUP,
            0,
            0,
            32,
            32,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    )
}

unsafe fn make_hud(
    r: RECT,
    work: RECT,
    window: Option<WindowTarget>,
    interactive: bool,
) -> (Box<hud::Hud>, Window) {
    let dir = Arc::new(ux_tests::TempDir::new("otter-item8"));
    let ui = hud::UiState::default();
    ui.interactive.set(interactive);
    ui.monitor_bounds.set(Some(work));
    let state = Box::new(hud::Hud {
        hint: Default::default(),
        launch: Box::new(move |_, fps, flags| {
            let dir = dir.clone();
            CaptureJob::spawn(move |cancel| {
                let s = Session::start(&dir.0, [64, 64], fps, 1000, 65536, 0, cancel)
                    .map_err(|e| e.to_string())?
                    .tick(0, || Ok([5, 6, 7, 255].repeat(64 * 64).into()))
                    .map_err(|e| e.to_string())?;
                while !flags.finish.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    std::thread::park_timeout(Duration::from_millis(1));
                }
                s.finish(40).map_err(|e| e.to_string())
            })
        }),
        rect: r,
        window,
        work,
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui,
    });
    let h = CreateDialogIndirectParamW(
        None,
        hud::template().as_ptr().cast(),
        None,
        Some(hud::proc),
        LPARAM(&*state as *const _ as isize),
    )
    .unwrap();
    (state, Window(h))
}

#[test]
fn webcam_preview_enforces_exclude_from_capture_and_snaps_four_corners() {
    with_private_input_desktop(|| unsafe {
        let owner = test_owner();
        let region = rect(100, 100, 740, 580);
        let flags = Arc::new(Controls::default());
        assert!(!flags.webcam_frame.is_active(), "webcam must default OFF");
        let preview =
            hud::webcam_preview::WebcamPreview::spawn(owner.0, region, flags.clone()).unwrap();
        let mut aff = 0;
        GetWindowDisplayAffinity(preview.hwnd(), &mut aff).unwrap();
        assert_eq!(aff, WDA_EXCLUDEFROMCAPTURE.0);

        flags
            .burnin
            .set_excluded([preview.hwnd().0 as isize, 0, 0, 0, 0, 0, 0, 0]);
        let mut prc = RECT::default();
        GetWindowRect(preview.hwnd(), &mut prc).unwrap();
        let center = POINT {
            x: (prc.left + prc.right) / 2,
            y: (prc.top + prc.bottom) / 2,
        };
        assert!(flags.burnin.is_excluded_point(center));

        // Wheel steps PipSize: Medium -> Large -> Medium -> Small.
        assert_eq!(preview.current_style().size, PipSize::Medium);
        for (delta, expected) in [
            (120, PipSize::Large),
            (-120, PipSize::Medium),
            (-120, PipSize::Small),
        ] {
            let wheel = WPARAM((delta as u16 as usize) << 16);
            SendMessageW(preview.hwnd(), WM_MOUSEWHEEL, Some(wheel), None);
            assert_eq!(preview.current_style().size, expected);
        }

        // 4-quadrant snap helper maps all 4 corners cleanly.
        for (x, y, corner) in [
            (150, 150, PipCorner::TopLeft),
            (680, 150, PipCorner::TopRight),
            (150, 520, PipCorner::BottomLeft),
            (680, 520, PipCorner::BottomRight),
        ] {
            assert_eq!(
                hud::webcam_preview::snap_corner_for_point(region, POINT { x, y }),
                corner
            );
        }
    });
}

#[test]
fn follow_cursor_toggle_shrinks_fullscreen_rect_and_disables_on_window_target() {
    with_private_input_desktop(|| unsafe {
        let full = rect(0, 0, 1920, 1080);
        let (hud_state, win) = make_hud(full, full, None, true);
        let h = win.0;
        assert!(!hud_state.flags.webcam_frame.is_active());
        assert!(!hud_state.flags.follow_enabled.load(Ordering::Acquire));

        let click = |id| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id as usize)),
                Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
            )
        };
        click(38);
        assert!(hud_state.flags.follow_enabled.load(Ordering::Acquire));
        let shrunk = hud_state.active_rect();
        assert_eq!(
            (shrunk.right - shrunk.left, shrunk.bottom - shrunk.top),
            (1280, 720)
        );
        assert!(hud_state
            .ui
            .frame_overlay
            .borrow()
            .as_ref()
            .unwrap()
            .has_follow_guide());

        click(12);
        assert!(!hud_state
            .ui
            .frame_overlay
            .borrow()
            .as_ref()
            .unwrap()
            .has_follow_guide());
        SendMessageW(h, burnin_hook::MSG_HOTKEY_FOLLOW, None, None);
        assert!(hud_state.flags.follow_locked.load(Ordering::Acquire));
        SendMessageW(h, burnin_hook::MSG_HOTKEY_FOLLOW, None, None);
        assert!(!hud_state.flags.follow_locked.load(Ordering::Acquire));
        click(13);
    });

    // This case also creates a dialog. Tear down the input thread (including any
    // IME windows) before closing its private desktop, just like the fullscreen case.
    with_private_input_desktop(|| unsafe {
        let src = Window(
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("target"),
                WS_POPUP,
                10,
                10,
                200,
                150,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        SetLayeredWindowAttributes(src.0, COLORREF(0), 255, LWA_ALPHA).unwrap();
        let _ = ShowWindow(src.0, SW_SHOWNOACTIVATE);
        let target = WindowTarget::bind(src.0).unwrap();
        let (hud_state, win) = make_hud(
            rect(10, 10, 210, 160),
            rect(0, 0, 1920, 1080),
            Some(target),
            false,
        );
        let h = win.0;
        assert!(appearance::tracks(h));
        assert!(!IsWindowEnabled(GetDlgItem(Some(h), 38).unwrap()).as_bool());
        drop(win);
        assert!(!IsWindow(Some(h)).as_bool() && !appearance::tracks(h));
        drop(hud_state);
    });
}

#[test]
fn webcam_disconnect_during_recording_gracefully_disables_pip_without_aborting() {
    let flags = Arc::new(Controls::default());
    let sample = convert_square(
        WebcamPixelFormat::Rgb32,
        &[40, 90, 200, 255].repeat(64 * 64),
        64,
        64,
        256,
    )
    .unwrap();
    flags.webcam_frame.set_active(true);
    flags.webcam_frame.publish(sample);

    let mut comp = FrameCompositor::default();
    let base: crate::pixels::Pixels = [12u8, 24, 36, 255].repeat(320 * 240).into();
    let clean = BurninSnapshot::default();
    let cam = current_webcam(&flags);
    let cam_ref = cam
        .as_ref()
        .map(|(f, seq, st, vu)| (f.bgra(), f.side(), *seq, *st, *vu));
    let with_cam = comp
        .admit_all(base.clone(), [320, 240], 1.0, &clean, cam_ref)
        .unwrap();
    assert_ne!(&*with_cam, &*base);

    // Simulate camera unplug mid-recording: PiP disappears cleanly without aborting screen capture.
    flags.webcam_frame.mark_disconnected();
    assert!(current_webcam(&flags).is_none());
    let recovered = comp
        .admit_all(base.clone(), [320, 240], 1.0, &clean, None)
        .unwrap();
    assert!(recovered.same_storage(&base));
    assert!(flags.webcam_frame.take_disconnected());

    unsafe {
        let (hud_state, win) = make_hud(rect(0, 0, 320, 240), rect(0, 0, 1920, 1080), None, false);
        hud_state.flags.webcam_frame.set_active(true);
        hud_state.flags.webcam_frame.mark_disconnected();
        SendMessageW(win.0, WM_TIMER, Some(WPARAM(hud::TIMER)), None);
        assert!(
            !hud_state.closing.get(),
            "unplug must never abort recording"
        );
        assert!(!hud_state.flags.webcam_frame.is_active());
    }
}
