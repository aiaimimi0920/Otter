//! Real modeless loops: keep sources enabled, arrows above previews, centers click-through, and release window pairs after completion.
use super::super::super as dialog;
use super::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::{core::w, Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled};

#[test]
fn slider_resizes_preview_to_original_pixels_without_moving_capture() {
    use windows::Win32::{Graphics::Gdi::GetPixel, UI::Input::KeyboardAndMouse::GetCapture};
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut input = manual_input();
        let crop = Region {
            left: 40,
            top: 60,
            width: 520,
            height: 280,
        };
        let mut bytes = [41u8, 70, 90, 255].repeat(520 * 280);
        bytes[(140 * 520 + 260) * 4..(140 * 520 + 261) * 4].copy_from_slice(&[2, 3, 251, 255]);
        let frame = Frame::new(520, 280, bytes.into()).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let source = Source {
            frames: VecDeque::new(),
            last: frame.clone(),
            calls: calls.clone(),
            gate: None,
        };
        input.movement = movement::State::new(crop);
        input.recording = State::new(None).with_panoramic(Default::default());
        input.recording.enabled = true;
        *input.job.borrow_mut() = SessionJob::start_panoramic_for(
            frame,
            source,
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        let panel = overlay::open(HWND::default(), &input).unwrap();
        let hwnd = panel.window.0;
        drive(hwnd, &input);
        dialog::tests::settle(hwnd, &input);
        let nav = &input.recording.nav;
        let bounds = || {
            let mut rc = RECT::default();
            GetWindowRect(hwnd, &mut rc).unwrap();
            rc
        };
        let initial = bounds();
        let snapshot = input.job.borrow().snapshot();
        let prefs = input.recording.panoramic_prefs();
        let hit = nav.viewport.get().unwrap();
        let slider = |msg, percent: i32| {
            let r = nav.zoom.strip();
            let x = r.left + (r.right - r.left) * percent / 100;
            let y = (r.top + r.bottom) / 2;
            let rect = bounds();
            assert_eq!(
                WindowFromPoint(POINT {
                    x: rect.left + x,
                    y: rect.top + y
                }),
                hwnd
            );
            SendMessageW(
                hwnd,
                msg,
                Some(WPARAM(usize::from(msg != WM_LBUTTONUP))),
                Some(LPARAM(((y << 16) | x) as isize)),
            );
        };
        let toolbar_span = || {
            let mut first = RECT::default();
            let mut last = RECT::default();
            GetWindowRect(GetDlgItem(Some(hwnd), 1).unwrap(), &mut first).unwrap();
            GetWindowRect(GetDlgItem(Some(hwnd), 2).unwrap(), &mut last).unwrap();
            (first.left, last.right)
        };
        let start_span = toolbar_span();
        slider(WM_LBUTTONDOWN, 92);
        assert!(GetCapture().is_invalid() && nav.zoom.projection().is_none());
        slider(WM_LBUTTONDOWN, 77);
        assert!(GetCapture().is_invalid());
        let first = nav.zoom.projection().unwrap().percent;
        assert!((1..100).contains(&first));
        dialog::tests::settle(hwnd, &input);
        slider(WM_LBUTTONDOWN, 77);
        assert_eq!(nav.zoom.projection().unwrap().percent, first + 5);
        dialog::tests::settle(hwnd, &input);
        slider(WM_LBUTTONDOWN, 5);
        assert_eq!(nav.zoom.projection().unwrap().percent, first);
        dialog::tests::settle(hwnd, &input);
        slider(WM_LBUTTONDOWN, 5);
        dialog::tests::settle(hwnd, &input);
        assert!(nav.zoom.projection().is_none());
        assert_eq!(bounds(), initial);
        slider(WM_LBUTTONDOWN, 12);
        assert_eq!(GetCapture(), hwnd);
        slider(WM_MOUSEMOVE, 40);
        assert!((1..100).contains(&nav.zoom.projection().unwrap().percent));
        assert!(!input.job.borrow().is_pending());
        slider(WM_MOUSEMOVE, 76);
        slider(WM_LBUTTONUP, 76);
        assert!(GetCapture().is_invalid());
        let expanded = bounds();
        assert!(expanded.right - expanded.left > initial.right - initial.left);
        assert_eq!(toolbar_span(), start_span);
        assert_eq!(nav.zoom.projection().unwrap().percent, 100);
        dialog::tests::settle(hwnd, &input);
        assert_eq!(bounds(), expanded);
        let enlarged = nav.viewport.get().unwrap();
        assert!(enlarged.right - enlarged.left > hit.right - hit.left);
        let x = (enlarged.left + enlarged.right) / 2;
        let y = (enlarged.top + enlarged.bottom) / 2;
        let pixel = |x| GetPixel(nav.surface.borrow().as_ref().unwrap().dc(), x, y);
        assert_eq!(pixel(x), crate::desktop::modal_shell::bgr(0xFB0302));
        assert_eq!(pixel(x + 1), crate::desktop::modal_shell::bgr(0x5A4629));
        assert_eq!(
            WindowFromPoint(POINT {
                x: expanded.left + x,
                y: expanded.top + y
            }),
            hwnd
        );
        slider(WM_LBUTTONDOWN, 70);
        slider(WM_MOUSEMOVE, 5);
        SendMessageW(hwnd, WM_CANCELMODE, None, None);
        assert!(GetCapture().is_invalid());
        dialog::tests::settle(hwnd, &input);
        assert_eq!(bounds(), initial);
        assert!(nav.zoom.projection().is_none());
        assert_eq!(nav.viewport.get(), Some(hit));
        assert_eq!(calls.load(Ordering::Acquire), 0);
        assert_eq!(input.job.borrow().snapshot(), snapshot);
        assert_eq!(input.movement.region(), crop);
        assert_eq!(input.recording.panoramic_prefs(), prefs);
    });
}

#[test]
fn upward_drag_on_left_branch_repaints_and_retargets_before_thumbnail_reply() {
    struct Page(u32);
    impl CaptureSource for Page {
        fn navigate(
            &mut self,
            axis: Axis,
            forward: bool,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            assert_eq!((axis, forward), (Axis::Vertical, false));
            self.0 -= 12;
            Ok(frame(46, self.0))
        }
        fn capture(
            &mut self,
            _: CaptureMode,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            Ok(frame(46, self.0))
        }
    }
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut input = manual_input();
        let crop = Region {
            left: 46,
            top: 73,
            width: 32,
            height: 48,
        };
        input.movement = movement::State::new(crop);
        input.recording = State::new(None).with_panoramic(Default::default());
        input.recording.enabled = true;
        *input.job.borrow_mut() = SessionJob::start_panoramic_for(
            frame(64, 73),
            Page(97),
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        let panel = overlay::open(HWND::default(), &input).unwrap();
        let hwnd = panel.window.0;
        for (x, dx) in [(64, 0), (58, -6), (52, -6), (46, -6)] {
            input
                .job
                .borrow_mut()
                .append_at(frame(x, 97), (dx, 0))
                .unwrap();
            dialog::tests::settle(hwnd, &input);
        }
        let nav = &input.recording.nav;
        let bounds = || {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).unwrap();
            r
        };
        let panel_rect = bounds();
        let hit = nav.viewport.get().unwrap();
        let x = (hit.left + hit.right) / 2;
        let y = (hit.top + hit.bottom) / 2;
        let point = |y: i32| LPARAM(((y << 16) | x) as isize);
        let orange_top = || {
            let surface = nav.surface.borrow();
            let dc = surface.as_ref().unwrap().dc();
            (0..panel_rect.bottom - panel_rect.top)
                .find(|&y| {
                    windows::Win32::Graphics::Gdi::GetPixel(dc, x, y)
                        == crate::desktop::modal_shell::bgr(0xFF9945)
                })
                .unwrap()
        };
        input.recording.schedule.borrow_mut().start(Instant::now());
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(point(y)));
        let before = orange_top();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as i32;
        let end = point(y - 8 * dpi / 96);
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), Some(end));
        let deadline = Instant::now() + Duration::from_secs(5);
        while input.job.borrow().snapshot().frame_count < 6 {
            dialog::handle(hwnd, WM_TIMER, WPARAM(TIMER), LPARAM(0));
            assert!(Instant::now() < deadline);
        }
        assert_eq!(
            input.job.borrow().snapshot().spatial_position,
            Some((-18, 12))
        );
        assert_eq!(
            input
                .recording
                .minimap
                .borrow()
                .as_ref()
                .unwrap()
                .frame_count,
            5
        );
        let moved = nav.viewport.get().unwrap();
        assert!(
            moved.top < hit.top && moved.bottom < hit.bottom,
            "{hit:?} -> {moved:?}"
        );
        assert_eq!(moved.left, hit.left);
        assert_eq!(before - orange_top(), hit.top - moved.top);
        let at = |y| {
            WindowFromPoint(POINT {
                x: panel_rect.left + x,
                y: panel_rect.top + y,
            })
        };
        assert_eq!(at(moved.top + 1), hwnd);
        assert_ne!(at(hit.bottom - 1), hwnd);
        assert_eq!(input.movement.region(), crop);
        assert_eq!(bounds(), panel_rect);
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(end));
        pump(hwnd, &input);
        assert_eq!(nav.viewport.get(), Some(moved));
        assert_eq!(
            input
                .recording
                .minimap
                .borrow()
                .as_ref()
                .unwrap()
                .frame_count,
            6
        );
        assert_eq!(bounds(), panel_rect);
    });
}

#[derive(Default)]
struct Positions {
    arrows: Cell<usize>,
    backing: Cell<usize>,
}
unsafe extern "system" fn observe_positions(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_WINDOWPOSCHANGING {
        let counts = &*(data as *const Positions);
        let count = if id == 1 {
            &counts.arrows
        } else {
            &counts.backing
        };
        count.set(count.get() + 1);
    }
    DefSubclassProc(hwnd, message, wp, lp)
}

#[test]
fn modeless_preview_has_only_arrow_hits_and_finishes_without_disabling_owner() {
    // Join the UI thread before closing its desktop. Even after the panel
    // and backing HWNDs are gone, thread-owned IME windows can block restore.
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let owner = crate::desktop::Window(
            CreateWindowExW(
                // Use the real topmost band, but only the test windows can influence hit-testing.
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("BUTTON"),
                w!("recording source fixture"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                900,
                700,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let before = GetForegroundWindow();
        let (mut input, _) = setup(vec![], None);
        input.movement = movement::State::new(Region {
            left: 100,
            top: 100,
            width: 32,
            height: 48,
        });
        let mut handles = Vec::new();
        let positions = Positions::default();
        let result = super::super::super::overlay::run_with(owner.0, &input, |hwnd| {
            assert!(IsWindowEnabled(owner.0).as_bool());
            assert_eq!(GetForegroundWindow(), before);
            let backing = HWND(GetPropW(hwnd, w!("Otter.LongCapture.Preview")).0);
            handles.extend([hwnd, backing]);
            assert_eq!(GetWindow(backing, GW_OWNER).unwrap(), owner.0);
            let mut current = GetWindow(hwnd, GW_HWNDNEXT).unwrap_or_default();
            while !current.is_invalid() && current != backing {
                current = GetWindow(current, GW_HWNDNEXT).unwrap_or_default();
            }
            assert_eq!(
                current, backing,
                "arrow window must remain above preview backing"
            );
            let mut outer = RECT::default();
            GetWindowRect(hwnd, &mut outer).unwrap();
            let mut origin = POINT::default();
            windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin)
                .ok()
                .unwrap();
            assert_eq!((origin.x, origin.y), (outer.left, outer.top));
            for id in 108..=111 {
                let child = GetDlgItem(Some(hwnd), id).unwrap();
                let mut rect = RECT::default();
                GetWindowRect(child, &mut rect).unwrap();
                let hit = WindowFromPoint(POINT {
                    x: (rect.left + rect.right) / 2,
                    y: (rect.top + rect.bottom) / 2,
                });
                assert_eq!(hit, child, "arrow must be visible and clickable");
            }
            let center = WindowFromPoint(POINT {
                x: (outer.left + outer.right) / 2,
                y: (outer.top + outer.bottom) / 2,
            });
            assert_eq!(center, owner.0, "preview pixels must not block the source");
            let arrows: Vec<_> = (108..=111)
                .map(|id| GetDlgItem(Some(hwnd), id).unwrap())
                .collect();
            let data = &positions as *const Positions as usize;
            for arrow in &arrows {
                assert!(SetWindowSubclass(*arrow, Some(observe_positions), 1, data).as_bool());
            }
            assert!(SetWindowSubclass(backing, Some(observe_positions), 2, data).as_bool());
            for _ in 0..3 {
                status(hwnd, crate::ui_text::text("long-capture-recording"));
            }
            assert_eq!(
                positions.arrows.get(),
                0,
                "status redraw must reuse arrow geometry"
            );
            assert!(
                positions.backing.replace(0) > 0,
                "status must still reach the backing"
            );
            input.job.borrow_mut().append(frame(0, 4)).unwrap();
            // Collect capture replies only; settle also collects new preview replies, preventing observation of the old-preview stage.
            let deadline = Instant::now() + Duration::from_secs(5);
            while input.job.borrow().snapshot().frame_count < 2 {
                dialog::handle(hwnd, WM_TIMER, WPARAM(TIMER), LPARAM(0));
                assert!(Instant::now() < deadline, "append reply did not arrive");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(input.job.borrow().snapshot().frame_count, 2);
            assert!(input.preview.borrow().is_none());
            assert_eq!(
                positions.backing.get(),
                0,
                "accepted frame must not redraw the old preview"
            );
            dialog::tests::settle(hwnd, &input);
            assert!(
                positions.backing.replace(0) > 0,
                "new preview must be presented"
            );
            positions.arrows.set(0);
            input.job.borrow_mut().append(frame(0, 8)).unwrap();
            dialog::tests::settle(hwnd, &input);
            assert_eq!(
                input.preview.borrow().as_ref().map(|i| (i.width, i.height)),
                Some((32, 56))
            );
            assert!(positions.backing.get() > 0, "new preview must be presented");
            assert!(
                positions.arrows.get() > 0,
                "changed preview size must relayout arrows"
            );
            let layouts = positions.arrows.get();
            status(hwnd, crate::ui_text::text("long-capture-record-stopped"));
            assert_eq!(positions.arrows.get(), layouts);
            for arrow in arrows {
                assert!(RemoveWindowSubclass(arrow, Some(observe_positions), 1).as_bool());
            }
            assert!(RemoveWindowSubclass(backing, Some(observe_positions), 2).as_bool());
            PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(1), LPARAM(0))?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            result.map(|image| (image.width, image.height)),
            Some((32, 56))
        );
        assert!(IsWindowEnabled(owner.0).as_bool());
        assert!(handles.iter().all(|hwnd| !IsWindow(Some(*hwnd)).as_bool()));
    });
}
