//! Hidden private HWND, direct button messages, no registered key, focus
//! manipulation, monitor lookup, capture source or desktop geometry query.
use super::*;
use std::sync::atomic::AtomicU32;
fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}
#[test]
fn placement_prefers_top_then_bottom_and_clamps_signed_physical_bounds() {
    let b = rect(-1600, -900, 0, 0);
    for (r, p) in [
        (rect(-1500, -800, -100, -200), (-1500, -860, false)),
        (rect(-1500, -900, -100, -100), (-1500, -100, true)),
        (rect(-1000, -900, -800, 0), (-1000, -60, true)),
        (b, (-1600, -60, true)),
    ] {
        assert_eq!(layout::anchor(r, b, 400, 60, 0), p);
    }
}
#[test]
fn recording_hud_stale_drag_cannot_move_window_or_release_new_capture() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
        let hud = Hud {
            hint: Default::default(),
            window: None,
            rect: rect(100, 100, 240, 240),
            work: rect(0, 0, 1920, 1080),
            launch: Box::new(|_, _, _| panic!("moving the HUD may not start recording")),
            flags: Default::default(),
            fps: Cell::new(30),
            last_status: Cell::new(None),
            closing: Cell::new(false),
            job: Default::default(),
            output: Default::default(),
            ui: Default::default(),
        };
        let window = crate::desktop::Window(
            CreateDialogIndirectParamW(
                None,
                template().as_ptr().cast(),
                None,
                Some(proc),
                LPARAM(&hud as *const _ as isize),
            )
            .unwrap(),
        );
        let other = crate::desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("capture fixture"),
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
        );
        let send = |msg, x: isize, y: isize| {
            SendMessageW(window.0, msg, None, Some(LPARAM(x | (y << 16))))
        };
        let bounds = || {
            let mut r = RECT::default();
            GetWindowRect(window.0, &mut r).unwrap();
            r
        };
        for cancel in [WM_CANCELMODE, WM_CAPTURECHANGED] {
            send(WM_LBUTTONDOWN, 2, 4);
            assert_ne!(GetCapture(), window.0);
            if cancel == WM_CANCELMODE {
                send(cancel, 0, 0);
                assert_ne!(GetCapture(), window.0);
            }
            SetCapture(other.0);
            assert_eq!(GetCapture(), other.0);
            let before = bounds();
            send(WM_MOUSEMOVE, 140, 120);
            send(WM_LBUTTONUP, 140, 120);
            assert!(GetDlgItem(Some(window.0), 21).is_err());
            assert_eq!(bounds(), before);
            assert_eq!(GetCapture(), other.0);
            ReleaseCapture().unwrap();
        }
    });
}

#[test]
fn private_recording_window_moves_minimizes_closes_and_rejects_protection() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        use windows::Win32::UI::HiDpi::*;
        struct Dpi(DPI_AWARENESS_CONTEXT);
        impl Drop for Dpi {
            fn drop(&mut self) {
                unsafe {
                    SetThreadDpiAwarenessContext(self.0);
                }
            }
        }
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(!previous.0.is_null());
        let _dpi = Dpi(previous);
        let make = || {
            crate::desktop::Window(
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("recording fixture"),
                    WS_POPUP,
                    -400,
                    -300,
                    80,
                    48,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            )
        };
        let source = make();
        SetLayeredWindowAttributes(source.0, COLORREF(0), 255, LWA_ALPHA).unwrap();
        let _ = ShowWindow(source.0, SW_SHOWNOACTIVATE);
        let target = WindowTarget::bind(source.0).unwrap();
        for (x, y) in [(-400, -300), (-200, -50)] {
            SetWindowPos(source.0, None, x, y, 80, 48, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            assert_eq!(
                window_capture::bounds(&target).unwrap(),
                rect(x, y, x + 80, y + 48)
            );
        }
        let _ = ShowWindow(source.0, SW_SHOWMINNOACTIVE);
        assert!(IsIconic(source.0).as_bool() && window_capture::bounds(&target).is_err());
        let _ = ShowWindow(source.0, SW_SHOWNOACTIVATE);
        assert!(window_capture::bounds(&target).is_ok());
        SetWindowDisplayAffinity(source.0, WDA_EXCLUDEFROMCAPTURE).unwrap();
        assert!(window_capture::bounds(&target).is_err());
        assert!(window_capture::Window::open(target.clone()).is_err());
        let mut affinity = 0;
        GetWindowDisplayAffinity(source.0, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        drop(source);
        assert!(window_capture::bounds(&target).is_err());
    });
}
#[test]
fn hidden_protected_hud_routes_fps_pause_resume_stop_to_private_worker() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("record-hud-{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
    std::fs::create_dir(&dir).unwrap();
    struct Empty(std::path::PathBuf);
    impl Drop for Empty {
        fn drop(&mut self) {
            std::fs::remove_dir(&self.0).unwrap();
        }
    }
    let _dir = Empty(dir.clone());
    let observed = Arc::new(AtomicU32::new(0));
    let o = observed.clone();
    let hud = Hud {
        hint: Default::default(),
        window: None,
        rect: rect(-100, -60, -50, 0),
        work: rect(-2000, -1200, 0, 0),
        launch: Box::new(move |_, fps, flags| {
            o.store(fps, Ordering::Release);
            let dir = dir.clone();
            CaptureJob::spawn(move |cancel| {
                let s = Session::start(&dir, [1, 1], fps, 1000, 4096, 0, cancel)
                    .map_err(|e| e.to_string())?;
                let s = s
                    .tick(0, || Ok(vec![9, 18, 29, 255].into()))
                    .map_err(|e| e.to_string())?;
                while !flags.finish.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    std::thread::park_timeout(Duration::from_millis(1));
                }
                s.finish(50).map_err(|e| e.to_string())
            })
        }),
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui: Default::default(),
    };
    unsafe {
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&hud as *const _ as isize),
        )
        .unwrap();
        let _window = crate::desktop::Window(h);
        assert!(!IsWindowVisible(h).as_bool());
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let mut bounds = RECT::default();
        GetWindowRect(h, &mut bounds).unwrap();
        assert!(
            bounds.bottom <= hud.rect.top
                || bounds.top >= hud.rect.bottom
                || bounds.right <= hud.rect.left
                || bounds.left >= hud.rect.right
        );
        let press = |id| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id as usize)),
                Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
            )
        };
        use otter_runtime::record_session::audio::Source;
        assert_eq!(*hud.flags.audio.lock().unwrap(), Source::Silent);
        use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        assert!(IsWindowEnabled(GetDlgItem(Some(h), 20).unwrap()).as_bool());
        for next in [Source::Loopback, Source::Silent] {
            press(14);
            assert_eq!(*hud.flags.audio.lock().unwrap(), next);
            if next == Source::Loopback {
                let mut label = [0u16; 160];
                let n = GetDlgItemTextW(h, 14, &mut label);
                assert_eq!(
                    String::from_utf16(&label[..n as usize]).unwrap(),
                    ui_text::text("record-audio-system")
                );
            }
            assert!(hud.job.borrow().is_none());
        }
        press(11);
        assert!(hud.flags.direct_mp4.load(Ordering::Acquire));
        press(19);
        assert!(!hud.flags.direct_mp4.load(Ordering::Acquire));
        press(19);
        assert!(hud.flags.direct_mp4.load(Ordering::Acquire));
        press(12);
        press(14);
        assert_eq!(*hud.flags.audio.lock().unwrap(), Source::Silent);
        assert_eq!(observed.load(Ordering::Acquire), 60);
        press(12);
        assert!(hud.flags.pause.load(Ordering::Acquire));
        press(12);
        assert!(!hud.flags.pause.load(Ordering::Acquire));
        press(13);
        assert!(hud.flags.finish.load(Ordering::Acquire));
        use std::os::windows::io::AsRawHandle;
        let handle = hud
            .job
            .borrow()
            .as_ref()
            .unwrap()
            .completion_handle()
            .unwrap()
            .as_raw_handle();
        assert_eq!(
            windows::Win32::System::Threading::WaitForSingleObject(HANDLE(handle), 5000),
            WAIT_OBJECT_0
        );
        SendMessageW(h, WM_TIMER, Some(WPARAM(TIMER)), Some(LPARAM(0)));
        let movie = hud.output.take().unwrap().unwrap().unwrap();
        assert!(movie.encoded_len() > 44);
        let grant = crate::install_file_leases::directories(&_dir.0, |_, _| Ok(())).unwrap();
        let existing = _dir.0.join("Recording.webp");
        std::fs::write(&existing, b"old").unwrap();
        crate::desktop::export_image_autosave::archive_file::Staged::prepare_recording(
            grant.last().unwrap(),
            movie,
            codec::Choice::full(codec::Format::Webp),
            &AtomicBool::new(false),
        )
        .unwrap()
        .commit_recording()
        .unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(), b"old");
        let output = std::fs::read_dir(&_dir.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p != &existing)
            .unwrap();
        assert_eq!(output.extension().unwrap(), "webp");
        let mut dec =
            image_webp::WebPDecoder::new(std::io::Cursor::new(std::fs::read(&output).unwrap()))
                .unwrap();
        let mut bytes = vec![0; dec.output_buffer_size().unwrap()];
        assert_eq!(dec.read_frame(&mut bytes).unwrap(), 50);
        assert_eq!(bytes[..3], [29, 18, 9]);
        std::fs::remove_file(output).unwrap();
        std::fs::remove_file(existing).unwrap();
        drop(grant);
        assert_eq!(std::fs::read_dir(&_dir.0).unwrap().count(), 0);
    }
}
#[test]
fn direct_mp4_stays_disabled_for_undersized_region_and_toggle_updates_status() {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    let status_text = |seconds: u64, fps: u32, kib: u64, key: &str| {
        ui_text::format(
            key,
            &[
                ("seconds", seconds.to_string().into()),
                ("fps", fps.to_string().into()),
                ("kib", kib.to_string().into()),
            ],
        )
    };
    let check = |bounds: RECT, expected_direct: bool| unsafe {
        let hud = Hud {
            hint: Default::default(),
            window: None,
            rect: bounds,
            work: rect(-2000, -1200, 0, 0),
            launch: Box::new(|_, _, _| Err(io::Error::other("unused"))),
            flags: Default::default(),
            fps: Cell::new(30),
            last_status: Cell::new(None),
            closing: Cell::new(false),
            job: Default::default(),
            output: Default::default(),
            ui: Default::default(),
        };
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&hud as *const _ as isize),
        )
        .unwrap();
        let _window = crate::desktop::Window(h);
        let press = |id| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id as usize)),
                Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
            )
        };
        let read_status = || {
            let mut buf = [0u16; 160];
            let n = GetDlgItemTextW(h, 10, &mut buf);
            String::from_utf16(&buf[..n as usize]).unwrap()
        };
        assert_eq!(read_status(), status_text(0, 30, 0, "record-status"));
        // A sentinel on this owned control detects even an identical WM_SETTEXT write.
        SetDlgItemTextW(h, 10, w!("sentinel")).unwrap();
        hud.flags.elapsed.store(999, Ordering::Release);
        status(h, &hud).unwrap();
        assert_eq!(read_status(), "sentinel");
        hud.flags.elapsed.store(1000, Ordering::Release);
        hud.flags.staged.store(1025, Ordering::Relaxed);
        status(h, &hud).unwrap();
        assert_eq!(read_status(), status_text(1, 30, 2, "record-status"));
        hud.flags.elapsed.store(0, Ordering::Release);
        hud.flags.staged.store(0, Ordering::Relaxed);
        press(11);
        assert_eq!(
            hud.flags.direct_mp4.load(Ordering::Acquire),
            expected_direct
        );
        assert_eq!(
            IsWindowEnabled(GetDlgItem(Some(h), 19).unwrap()).as_bool(),
            expected_direct
        );
        if expected_direct {
            assert_eq!(read_status(), status_text(0, 60, 0, "record-direct-status"));
            press(19);
            assert!(!hud.flags.direct_mp4.load(Ordering::Acquire));
            assert_eq!(read_status(), status_text(0, 60, 0, "record-status"));
            press(19);
            assert!(hud.flags.direct_mp4.load(Ordering::Acquire));
            assert_eq!(read_status(), status_text(0, 60, 0, "record-direct-status"));
        } else {
            assert_eq!(read_status(), status_text(0, 60, 0, "record-status"));
        }
    };
    check(rect(-300, -200, -268, -168), false);
    check(rect(-300, -200, -250, -140), true);
}

#[test]
fn fullscreen_region_places_protected_hud_without_no_space_error_and_switches_segments() {
    let full = rect(0, 0, 1920, 1080);
    let hud = Hud {
        hint: Default::default(),
        window: None,
        rect: full,
        work: full,
        launch: Box::new(|_, _, _| Err(io::Error::other("unused"))),
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui: Default::default(),
    };
    unsafe {
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&hud as *const _ as isize),
        )
        .unwrap();
        let _window = crate::desktop::Window(h);
        assert!(
            hud.output.borrow().is_none(),
            "fullscreen region must not fail with record-no-space"
        );
        let press = |id| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id as usize)),
                Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
            )
        };
        press(layout::ID_FPS_15);
        assert_eq!(hud.fps.get(), 15);
        press(layout::ID_MODE_DIRECT);
        assert_eq!(hud.fps.get(), 15);
        assert!(hud.flags.direct_mp4.load(Ordering::Acquire));
        press(layout::ID_MODE_TRIM);
        assert!(!hud.flags.direct_mp4.load(Ordering::Acquire));

        use otter_runtime::record_session::audio::Source;
        press(layout::ID_AUDIO_SYS);
        assert_eq!(*hud.flags.audio.lock().unwrap(), Source::Loopback);
        press(layout::ID_AUDIO_SYS);
        assert_eq!(*hud.flags.audio.lock().unwrap(), Source::Silent);

        assert!(!hud.ui.countdown_enabled.get());
        press(layout::ID_DELAY_3S);
        assert!(hud.ui.countdown_enabled.get());
        press(layout::ID_DELAY_3S);
        assert!(!hud.ui.countdown_enabled.get());
    }
}
