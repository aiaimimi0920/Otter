//! Drive the actual non-modal sidecar and its GDI source without touching
//! foreign windows, the clipboard, the cursor or global shortcut registration.
use super::*;
use crate::desktop::{self, capture_input, file_dialog, open_job};
use otter_core::wave3_prefs::{LongCaptureMode, PanoramicCropMode};
use windows::{core::w, Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled};

unsafe fn pump_until(note: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut msg = MSG::default();
    while !done() {
        assert!(Instant::now() < deadline, "{note}");
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        } else {
            let _ = MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT);
        }
    }
}

unsafe fn drag_view(hwnd: HWND, input: &Input, dx: i32, dy: i32) {
    drag_path(hwnd, input, &[(dx * 12, dy * 12)]);
}

unsafe fn drag_path(hwnd: HWND, input: &Input, moves: &[(i32, i32)]) {
    drag_from(hwnd, input, WM_LBUTTONDOWN, moves);
}

unsafe fn panel_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).unwrap();
    rect
}

unsafe fn drag_from(hwnd: HWND, input: &Input, down: u32, moves: &[(i32, i32)]) {
    let rect = input.recording.nav.viewport.get().unwrap();
    let (x, y) = ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
    let mut outer = RECT::default();
    GetWindowRect(hwnd, &mut outer).unwrap();
    assert_eq!(
        WindowFromPoint(POINT {
            x: outer.left + x,
            y: outer.top + y
        }),
        hwnd
    );
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as i32;
    let point = |x: i32, y: i32| LPARAM((x as u16 as u32 | ((y as u16 as u32) << 16)) as isize);
    let mut end = point(x, y);
    SendMessageW(hwnd, down, Some(WPARAM(1)), Some(point(x, y)));
    assert_eq!(
        windows::Win32::UI::Input::KeyboardAndMouse::GetCapture(),
        hwnd
    );
    for &(dx, dy) in moves {
        end = point(x + dx * dpi / 96, y + dy * dpi / 96);
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), Some(end));
    }
    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(end));
    assert_ne!(
        windows::Win32::UI::Input::KeyboardAndMouse::GetCapture(),
        hwnd
    );
    assert_eq!(panel_rect(hwnd), outer);
}

unsafe fn assert_side_arrows(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    for id in [109, 110] {
        let button = GetDlgItem(Some(hwnd), id).unwrap();
        assert!(IsWindowEnabled(button).as_bool() && IsWindowVisible(button).as_bool());
        let mut r = RECT::default();
        GetWindowRect(button, &mut r).unwrap();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        assert_eq!(
            WindowFromPoint(POINT {
                x: r.left + w / 2,
                y: r.top + h / 2
            }),
            button
        );
        // Read the actual child surface after the parent clip changed, not a
        // WM_PRINTCLIENT redraw which would hide a stale/blank button.
        let dc = GetDC(Some(button));
        let ink = (h / 3..2 * h / 3).any(|y| {
            (w / 3..2 * w / 3).any(|x| {
                let c = GetPixel(dc, x, y).0;
                c != u32::MAX && (c & 255) > 135 && ((c >> 8) & 255) > 135
            })
        });
        ReleaseDC(Some(button), dc);
        assert!(ink, "arrow {id} was not repainted at {r:?}");
    }
}

unsafe fn prepare_panel(r: Region) -> Input {
    let _ = presented_sample(r, fixture::pixel(136, 136));
    ui::prepare_recording(
        RECT {
            left: r.left,
            top: r.top,
            right: r.left + r.width,
            bottom: r.top + r.height,
        },
        &std::rc::Rc::new(Cell::new(true)),
        Default::default(),
        Default::default(),
    )
    .unwrap()
    .0
}

#[test]
#[ignore = "explicit visible owned-window GDI gate for panning over a changing page"]
fn owned_panorama_drag_without_vertical_scroll_captures_an_animated_footer() {
    unsafe {
        initialize_process_dpi();
        let _com = desktop::Apartment::new().unwrap();
        let source = fixture::Fixture::animated_footer();
        let r = source.region;
        let input = prepare_panel(r);
        let panel = overlay::open(HWND::default(), &input).unwrap();
        let hwnd = panel.window.0;
        pump_until("initial viewport", || {
            input.recording.nav.viewport.get().is_some()
        });
        let anchor = panel_rect(hwnd);
        drag_from(hwnd, &input, WM_LBUTTONDBLCLK, &[(0, 2), (1, 4), (0, 6)]);
        pump_until("animated footer not captured", || {
            assert!(input.recording.running(), "{:?}", input.error.borrow());
            input
                .recording
                .minimap
                .borrow()
                .as_ref()
                .is_some_and(|m| m.active_viewport == (0, 19, 128, 96))
        });
        assert_eq!(
            input.movement.region(),
            Region {
                top: r.top + 19,
                ..r
            }
        );
        assert_eq!(panel_rect(hwnd), anchor);
        assert_side_arrows(hwnd);
        SendMessageW(GetDlgItem(Some(hwnd), 1).unwrap(), BM_CLICK, None, None);
        pump_until("finish with animation", || !IsWindow(Some(hwnd)).as_bool());
        let out = input.output.take().unwrap();
        assert_eq!((out.width, out.height), (128, 115));
        for (i, p) in out.pixels.chunks_exact(4).enumerate() {
            if i == 102 * 128 + 44 {
                assert_eq!(&p[1..], &[230, 20, 255]);
            } else {
                assert_eq!(
                    p,
                    fixture::pixel(136 + (i % 128) as i32, 136 + (i / 128) as i32),
                    "pixel {i}"
                );
            }
        }
    }
}

#[test]
#[ignore = "explicit visible owned-window GDI gate for no-scroll viewport fallback"]
fn owned_panorama_ignoring_horizontal_wheel_pans_clamps_and_reverses() {
    unsafe {
        initialize_process_dpi();
        let _com = desktop::Apartment::new().unwrap();
        check_bottom_turn();
        let source = fixture::Fixture::vertical_only();
        let r = source.region;
        let input = prepare_panel(r);
        let panel = overlay::open(HWND::default(), &input).unwrap();
        let hwnd = panel.window.0;
        let anchor = panel_rect(hwnd);
        let click = |id| {
            SendMessageW(GetDlgItem(Some(hwnd), id).unwrap(), BM_CLICK, None, None);
        };
        let expect = |x: i32, y: i32| {
            pump_until(&format!("missing physical view {x},{y}"), || {
                assert!(IsWindow(Some(hwnd)).as_bool(), "{:?}", input.error.borrow());
                input
                    .recording
                    .minimap
                    .borrow()
                    .as_ref()
                    .is_some_and(|m| m.active_viewport == (x.into(), y.into(), 128, 96))
            });
            let current = input.movement.region();
            assert_eq!(panel_rect(hwnd), anchor, "panel moved at {x},{y}");
            assert_eq!(
                current,
                Region {
                    left: r.left + x,
                    ..r
                }
            );
            let _ = presented_sample(current, fixture::pixel(136 + x, 136 + y));
            assert_side_arrows(hwnd);
        };
        expect(0, 0);
        click(110);
        expect(24, 0);
        click(110);
        pump_until("right boundary", || {
            let mut text = [0u16; 128];
            let n = GetDlgItemTextW(hwnd, 103, &mut text) as usize;
            text[..n]
                .iter()
                .copied()
                .eq(tr("long-capture-nav-boundary").encode_utf16())
        });
        assert_eq!(input.job.borrow().snapshot().frame_count, 2);
        drag_view(hwnd, &input, -2, 0);
        expect(-8, 0);
        assert_eq!(
            source.ignored_steps(),
            4,
            "each queued step tries the wheel"
        );
        click(111);
        expect(-8, 8);
        assert_eq!(input.job.borrow().snapshot().axis, Some(Axis::Vertical));
        click(110);
        expect(17, 8);
        drag_view(hwnd, &input, 1, 0);
        expect(24, 8);
        assert_eq!(source.ignored_steps(), 6, "a lock cannot bypass the wheel");
        drag_view(hwnd, &input, 0, -1);
        expect(24, 0);
        drag_view(hwnd, &input, 0, 1);
        expect(24, 8);
        assert_eq!(source.ignored_steps(), 6, "no trailing lateral step");
        // Turn while a horizontal wheel is still pending, without releasing
        // capture. Neither the remaining travel nor the old pan may leak.
        drag_path(hwnd, &input, &[(-22, 0), (-22, -4), (-22, -10)]);
        expect(24, 0);
        drag_view(hwnd, &input, 0, 1);
        expect(24, 8);
        click(1);
        pump_until("finish after physical steps", || {
            !IsWindow(Some(hwnd)).as_bool()
        });
        let out = input.output.take().unwrap();
        assert_eq!((out.width, out.height), (160, 104));
        for (i, p) in out.pixels.chunks_exact(4).enumerate() {
            assert_eq!(
                p,
                fixture::pixel(128 + (i % 160) as i32, 136 + (i / 160) as i32),
                "pixel {i}"
            );
        }
    }
}

// Leave the original wheel hit on both axes, then come back up via page
// scroll, not a physical crop translation of the same desktop pixels.
unsafe fn check_bottom_turn() {
    let source = fixture::Fixture::vertical_only();
    let r = Region {
        width: 80,
        height: 72,
        ..source.region
    };
    let input = prepare_panel(r);
    let panel = overlay::open(HWND::default(), &input).unwrap();
    let hwnd = panel.window.0;
    pump_until("bottom turn viewport", || {
        input.recording.nav.viewport.get().is_some()
    });
    let anchor = panel_rect(hwnd);
    let step = |dx, dy, x, y, page| {
        drag_view(hwnd, &input, dx, dy);
        let expected = (i64::from(x), i64::from(y + page), 80, 72);
        pump_until(&format!("bottom turn {expected:?}"), || {
            assert!(input.recording.running(), "{:?}", input.error.borrow());
            input
                .recording
                .minimap
                .borrow()
                .as_ref()
                .is_some_and(|m| m.active_viewport == expected)
        });
        assert_eq!(
            input.movement.region(),
            Region {
                left: r.left + x,
                top: r.top + y,
                ..r
            }
        );
        assert_eq!(panel_rect(hwnd), anchor);
        let _ = presented_sample(
            input.movement.region(),
            fixture::pixel(136 + x, 136 + y + page),
        );
    };
    step(0, 1, 0, 0, 8);
    for y in [14, 28, 42, 48] {
        step(0, 1, 0, y, 8);
    }
    // One left step at the bottom, then up: only the page may move.
    step(-1, 0, -8, 48, 8);
    step(0, -1, -8, 48, 0);
    step(0, 1, -8, 48, 8);
    for x in [8, 24, 40, 56] {
        step(1, 0, x, 48, 8);
    }
    step(0, -1, 56, 48, 0);
    step(0, 1, 56, 48, 8);
    assert_eq!(source.ignored_steps(), 5);
    SendMessageW(GetDlgItem(Some(hwnd), 1).unwrap(), BM_CLICK, None, None);
    pump_until("finish bottom turn", || !IsWindow(Some(hwnd)).as_bool());
    assert!(input.output.borrow().is_some());
}

#[test]
#[ignore = "explicit visible owned-window GDI gate for viewport drag and arrow scrolling"]
fn owned_panorama_viewport_drag_and_arrows_scroll_original_window_and_stitch() {
    unsafe {
        initialize_process_dpi();
        let _com = desktop::Apartment::new().unwrap();
        let source = fixture::Fixture::start();
        let r = source.region;
        let input = prepare_panel(r);
        let panel = overlay::open(HWND::default(), &input).unwrap();
        let hwnd = panel.window.0;
        let await_position = |x: i32, y: i32| {
            pump_until(&format!("missing driven viewport {x},{y}"), || {
                assert!(IsWindow(Some(hwnd)).as_bool(), "{:?}", input.error.borrow());
                input
                    .recording
                    .minimap
                    .borrow()
                    .as_ref()
                    .is_some_and(|mm| mm.active_viewport == (x.into(), y.into(), 128, 96))
            });
            let _ = presented_sample(r, fixture::pixel(136 + x, 136 + y));
            assert_eq!(
                input.movement.region(),
                r,
                "the desktop selection must not move"
            );
        };
        let button = |id| GetDlgItem(Some(hwnd), id).unwrap();
        let click = |id| {
            assert!(IsWindowEnabled(button(id)).as_bool(), "disabled {id}");
            SendMessageW(button(id), BM_CLICK, None, None);
        };
        let drag = |dx, dy| drag_view(hwnd, &input, dx, dy);
        await_position(0, 0);
        drag(0, 2);
        await_position(0, 16);
        assert_side_arrows(hwnd);
        click(108);
        await_position(0, 8);
        // An explicit turn after Auto locks an axis must still scroll the page.
        assert_eq!(input.job.borrow().snapshot().axis, Some(Axis::Vertical));
        click(110);
        await_position(8, 8);
        assert_eq!(input.job.borrow().snapshot().axis, Some(Axis::Horizontal));
        drag_path(hwnd, &input, &[(0, -6), (5, -7), (2, -9), (0, -12)]);
        await_position(8, 0);
        drag(0, 1);
        await_position(8, 8);
        click(overlay::sidecar_ui::ID_SC_2D);
        drag(-1, 0);
        await_position(0, 8);
        click(111);
        await_position(0, 16);
        click(109);
        await_position(-8, 16);
        click(1);
        pump_until("finish after navigation", || {
            !IsWindow(Some(hwnd)).as_bool()
        });
        let image = input.output.take().unwrap();
        // The central strip is the largest complete rectangle. The left/right
        // excursions have different heights and must not leak into the crop.
        assert_eq!((image.width, image.height), (128, 112));
        for (i, p) in image.pixels.chunks_exact(4).enumerate() {
            assert_eq!(
                p,
                fixture::pixel(136 + (i % 128) as i32, 136 + (i / 128) as i32),
                "pixel {i}"
            );
        }
    }
}

#[test]
#[ignore = "explicit visible owned-window GDI gate for the detached panoramic session"]
fn owned_panorama_tracks_turns_retraces_and_delivers_transparent_envelope() {
    unsafe {
        initialize_process_dpi();
        let _com = desktop::Apartment::new().unwrap();
        let host = desktop::State::new(None, false).unwrap();
        host.modals.register(&host.file_dialog);
        let owner = desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let mut source = fixture::Fixture::start();
        let r = source.region;
        let _ = presented_sample(r, fixture::pixel(136, 136));
        let recorder = &host.long_recorder;
        let picker = file_dialog::Guard::begin(&host.capture_active).unwrap();
        recorder
            .start(
                &host,
                RECT {
                    left: r.left,
                    top: r.top,
                    right: r.left + r.width,
                    bottom: r.top + r.height,
                },
                capture_input::Hidden(Vec::new()),
                desktop::desktop_icons::TempHideGuard::enter(false),
            )
            .unwrap();
        drop(picker);
        let mut hwnd = HWND::default();
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(find_dialog),
            LPARAM(&mut hwnd as *mut HWND as isize),
        );
        assert!(!hwnd.is_invalid());
        let input = &*(GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *const Input);
        let click = |id| {
            let button = GetDlgItem(Some(hwnd), id).unwrap();
            assert!(IsWindowEnabled(button).as_bool());
            SendMessageW(button, BM_CLICK, None, None);
        };
        // Change mode and crop without waiting for the first preview to finish.
        click(overlay::sidecar_ui::ID_SC_2D);
        click(overlay::sidecar_ui::ID_SC_CROP);
        let path = [
            (0, 0),
            (29, -19),
            (60, 4),
            (60, 36),
            (12, 36),
            (-21, 13),
            (0, 0),
        ];
        for (i, &(x, y)) in path.iter().enumerate() {
            if i > 0 {
                let (px, py) = path[i - 1];
                source.drag_by(px - x, py - y);
                let _ = presented_sample(r, fixture::pixel(136 + x, 136 + y));
            }
            pump_until(&format!("missing viewport {i}: {x},{y}"), || {
                assert!(!recorder.finished());
                for id in [
                    overlay::sidecar_ui::ID_SC_1D,
                    overlay::sidecar_ui::ID_SC_STICKY,
                ] {
                    assert!(
                        IsWindowEnabled(GetDlgItem(Some(hwnd), id).unwrap()).as_bool(),
                        "button {id} flickered"
                    );
                }
                input.recording.minimap.borrow().as_ref().is_some_and(|m| {
                    m.frame_count == i + 1 && m.active_viewport == (x.into(), y.into(), 128, 96)
                })
            });
        }
        assert!(
            input
                .recording
                .minimap
                .borrow()
                .as_ref()
                .unwrap()
                .loop_closed
        );
        assert!(capture_input::finish_route::request(&host.capture_active));
        pump_until("finish did not drain", || recorder.finished());
        recorder.settle(owner.0, &host);
        assert_eq!(
            host.long_capture_prefs.get().last_mode,
            LongCaptureMode::Panoramic2D
        );
        assert_eq!(
            host.long_capture_prefs.get().crop_mode,
            PanoramicCropMode::FullEnvelopeTransparent
        );
        assert!(host.wave3_prefs_update_requested.get());
        open_job::finish(owner.0, &host, true);
        let pins = host.new_pin.take().unwrap();
        assert_eq!(pins.len(), 1);
        let image = &pins[0].image;
        assert_eq!((image.width, image.height), (209, 151));
        for (i, pixel) in image.pixels.chunks_exact(4).enumerate() {
            let x = (i % 209) as i32 - 21;
            let y = (i / 209) as i32 - 19;
            if path
                .iter()
                .any(|&(ox, oy)| (0..128).contains(&(x - ox)) && (0..96).contains(&(y - oy)))
            {
                assert_eq!(pixel, fixture::pixel(136 + x, 136 + y), "covered {x},{y}");
            } else {
                assert_eq!(pixel[3], 0, "hole {x},{y}");
            }
        }
        assert!(hook::test_inactive());
    }
}
