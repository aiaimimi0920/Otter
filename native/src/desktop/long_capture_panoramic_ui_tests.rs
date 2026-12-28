//! UI & overlay integration tests for W3-3 panoramic sidecar HUD:
//! default/remembered `1D`/`2D` prefs, 3-state crop cycle, `WS_EX_NOACTIVATE` +
//! `WDA_EXCLUDEFROMCAPTURE` + center click-through, and toolbar button hit-testing.
use super::*;
use crate::long_capture::{CaptureMode, CaptureSource, Frame, OutputTarget, SessionJob};
use otter_core::wave3_prefs::{LongCaptureMode, LongCapturePrefs, PanoramicCropMode};
use std::sync::atomic::AtomicBool;

struct DummySource(u32, u32);
impl CaptureSource for DummySource {
    fn capture(&mut self, _: CaptureMode, _: &AtomicBool) -> std::result::Result<Frame, String> {
        Frame::new(
            self.0,
            self.1,
            [40u8, 60, 90, 255]
                .repeat((self.0 * self.1) as usize)
                .into(),
        )
        .map_err(|e| format!("{e:?}"))
    }
}

fn panoramic_input(prefs: LongCapturePrefs) -> Input {
    let first = Frame::new(64, 48, [40u8, 60, 90, 255].repeat(64 * 48).into()).unwrap();
    let job =
        SessionJob::start_panoramic_for(first, DummySource(64, 48), prefs, OutputTarget::Capture)
            .unwrap();
    let region = Region {
        left: 100,
        top: 100,
        width: 64,
        height: 48,
    };
    let flag = std::rc::Rc::new(Cell::new(false));
    let mut input = Input::new(job, region, Axis::Vertical, &flag, None);
    input.recording = input.recording.with_panoramic(prefs);
    input
}

#[test]
fn panoramic_crop_dashes_and_hole_matte_follow_requested_mode_before_worker_reply() {
    use crate::desktop::modal_shell::bgr;
    use crate::long_capture::{PanoramicMinimap, SpatialComposite};
    let mut prefs = LongCapturePrefs {
        last_mode: LongCaptureMode::Panoramic2D,
        ..Default::default()
    };
    let input = panoramic_input(prefs);
    let mut pixels = [40u8, 60, 90, 255].repeat(100 * 80);
    for y in 20..50 {
        pixels[(y * 100 + 20) * 4..(y * 100 + 60) * 4].fill(255);
    }
    for y in 0..40 {
        pixels[(y * 100 + 80) * 4..(y * 100 + 100) * 4].fill(0);
    }
    input.recording.minimap.replace(Some(PanoramicMinimap {
        detail: None,
        image: SpatialComposite {
            x: -40,
            y: -20,
            width: 100,
            height: 80,
            pixels: pixels.into(),
        },
        envelope_size: (200, 160),
        max_rect: (0, 0, 160, 160),
        active_viewport: (0, 20, 80, 60),
        coverage_pct: 90,
        exposure: Default::default(),
        has_holes: true,
        sticky_detected: false,
        loop_closed: false,
        frame_count: 3,
    }));
    unsafe {
        let stage = RECT {
            left: 0,
            top: 0,
            right: 110,
            bottom: 90,
        };
        let dib = crate::software_dib::Bitmap::new(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: 110,
                height: 90,
            },
        )
        .unwrap();
        let dc = dib.dc();
        let blue = bgr(0x2388FF);
        for (mode, right) in [
            (PanoramicCropMode::MaxCompleteRect, 85),
            (PanoramicCropMode::FullEnvelopeTransparent, 105),
            (PanoramicCropMode::FullEnvelopeBackgroundFill, 105),
        ] {
            prefs.crop_mode = mode;
            input.recording.set_panoramic_prefs(prefs);
            let (_, active, crop) = geometry(stage, &input).unwrap();
            assert_eq!(
                active,
                RECT {
                    left: 25,
                    top: 25,
                    right: 65,
                    bottom: 55
                }
            );
            assert_eq!(
                crop,
                RECT {
                    left: 5,
                    top: 5,
                    right,
                    bottom: 85
                }
            );
            sidecar_minimap::paint_minimap(dc, stage, &input, Graphite::Light, 96);
            assert_eq!(GetPixel(dc, right - 1, 16), blue);
            assert_ne!(GetPixel(dc, right - 1, 21), blue, "gap in dashed border");
            assert_ne!(
                GetPixel(dc, if right == 85 { 104 } else { 84 }, 16),
                blue,
                "stale outline"
            );
            assert_eq!(
                GetPixel(dc, 28, 34),
                bgr(0xFF6029),
                "distinct draggable viewport"
            );
            assert_eq!(GetPixel(dc, 27, 34), bgr(0x171E28), "outer keyline");
            assert_eq!(GetPixel(dc, 30, 34), bgr(0x171E28), "inner keyline");
            assert_eq!(GetPixel(dc, 31, 34), bgr(0xFFFFFF), "white paper");
            let matte = if mode == PanoramicCropMode::FullEnvelopeBackgroundFill {
                bgr(0x5A3C28)
            } else {
                bgr(0x181C24)
            };
            assert_eq!(GetPixel(dc, 95, 15), matte, "{mode:?}");
        }
        assert_eq!(
            input
                .recording
                .minimap
                .borrow()
                .as_ref()
                .unwrap()
                .image
                .pixels[(10 * 100 + 90) * 4 + 3],
            0
        );
    }
}

#[test]
fn long_capture_allows_ctrl_1_cancel_and_delivery_then_finishes_once() {
    use crate::desktop::{self, capture_input, file_dialog, global_capture, open_job};
    use std::time::{Duration, Instant};
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _com = desktop::Apartment::new().unwrap();
        let host = desktop::State::new(None, false).unwrap();
        host.modals.register(&host.file_dialog);
        global_capture::update(&host, true, |_, _| Ok(())).unwrap();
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
        let recorder = &host.long_recorder;
        let picker = file_dialog::Guard::begin(&host.capture_active).unwrap();
        let mut input = panoramic_input(host.long_capture_prefs.get());
        input.finish = finish::State::new(host.capture_active.clone());
        let region = input.movement.region();
        recorder
            .open(
                input,
                region,
                Default::default(),
                capture_input::Hidden(Vec::new()),
                desktop::desktop_icons::TempHideGuard::enter(false),
            )
            .unwrap();
        drop(picker);
        for deliver in [false, true] {
            assert!(capture_input::exclusive_available(&host));
            let mut count = 0;
            global_capture::dispatch_primary_for_test(owner.0, &host, |cmd| {
                count += 1;
                assert_eq!(cmd, capture_input::DEFAULT);
                let _capture = file_dialog::Guard::begin(&host.capture_active).unwrap();
                let _dialog = file_dialog::Guard::begin(&host.file_dialog).unwrap();
                let _pause = recorder.pause().unwrap();
                assert!(capture_input::finish_route::request(&host.capture_active));
                capture_input::run_destination(owner.0, &host, true, || {
                    Ok(deliver.then(|| Image {
                        width: 1,
                        height: 1,
                        pixels: vec![9, 8, 7, 255].into(),
                    }))
                })
                .unwrap();
            });
            assert_eq!(count, 1);
            open_job::finish(owner.0, &host, true);
            if deliver {
                let pins = host.new_pin.take().unwrap();
                assert_eq!(pins.len(), 1);
                assert_eq!(pins[0].image.pixels.as_ref(), &[9, 8, 7, 255]);
            } else {
                assert!(host.new_pin.borrow().is_none());
            }
            assert!(recorder.occupied() && !recorder.finished());
        }
        assert!(capture_input::finish_route::request(&host.capture_active));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut msg = MSG::default();
        while !recorder.finished() {
            assert!(Instant::now() < deadline, "long capture did not finish");
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                let _ = MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT);
            }
        }
        recorder.settle(owner.0, &host);
        open_job::finish(owner.0, &host, true);
        let pins = host.new_pin.take().unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(
            pins[0].image.pixels.as_ref(),
            [40u8, 60, 90, 255].repeat(64 * 48)
        );
        recorder.settle(owner.0, &host);
        assert!(
            !recorder.occupied()
                && host.open_job.borrow().is_none()
                && host.new_pin.borrow().is_none()
        );
    });
}

#[test]
fn long_capture_panoramic_prefs_default_remember_and_cycle_crop_mode() {
    use super::super::super::tests::settle;
    unsafe {
        let fresh = LongCapturePrefs::default();
        assert_eq!(fresh.last_mode, LongCaptureMode::Auto1D);
        assert!(fresh.sticky_filter);
        assert_eq!(fresh.crop_mode, PanoramicCropMode::MaxCompleteRect);

        let input = panoramic_input(fresh);
        let dlg = crate::desktop::Window(
            CreateDialogIndirectParamW(
                None,
                layout::template().as_ptr().cast(),
                None,
                Some(procedure),
                LPARAM(&input as *const _ as isize),
            )
            .unwrap(),
        );
        // Crop cycle is ignored while in 1D mode.
        assert!(handle_command(dlg.0, &input, ID_SC_CROP as usize));
        assert_eq!(
            input.recording.panoramic_prefs().crop_mode,
            PanoramicCropMode::MaxCompleteRect
        );
        // Switch to 2D mode -> remembered in panoramic_prefs.
        assert!(handle_command(dlg.0, &input, ID_SC_2D as usize));
        assert_eq!(
            input.recording.panoramic_prefs().last_mode,
            LongCaptureMode::Panoramic2D
        );
        // An in-flight preview may delay a click, but it must not discard it.
        assert!(input.job.borrow().is_pending());
        assert!(handle_command(dlg.0, &input, ID_SC_CROP as usize));
        assert_eq!(
            input.recording.panoramic_prefs().crop_mode,
            PanoramicCropMode::FullEnvelopeTransparent
        );
        settle(dlg.0, &input);
        assert_eq!(
            input.job.borrow().snapshot().panoramic.unwrap().crop_mode,
            PanoramicCropMode::FullEnvelopeTransparent
        );
        assert!(handle_command(dlg.0, &input, ID_SC_CROP as usize));
        settle(dlg.0, &input);
        assert_eq!(
            input.recording.panoramic_prefs().crop_mode,
            PanoramicCropMode::FullEnvelopeBackgroundFill
        );
        assert!(handle_command(dlg.0, &input, ID_SC_CROP as usize));
        settle(dlg.0, &input);
        assert_eq!(
            input.recording.panoramic_prefs().crop_mode,
            PanoramicCropMode::MaxCompleteRect
        );
        // Switch back to 1D and toggle sticky filter.
        assert!(handle_command(dlg.0, &input, ID_SC_1D as usize));
        settle(dlg.0, &input);
        assert_eq!(
            input.recording.panoramic_prefs().last_mode,
            LongCaptureMode::Auto1D
        );
        assert!(handle_command(dlg.0, &input, ID_SC_STICKY as usize));
        settle(dlg.0, &input);
        assert!(!input.recording.panoramic_prefs().sticky_filter);
    }
}

#[test]
fn long_capture_panoramic_sidecar_is_non_activating_excluded_and_click_through() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let owner = crate::desktop::Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("BUTTON"),
                w!("panoramic source fixture"),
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
        let before_fg = GetForegroundWindow();
        let mut input = panoramic_input(LongCapturePrefs {
            last_mode: LongCaptureMode::Panoramic2D,
            ..Default::default()
        });
        input.theme = neuro_mini_ui::theme::Preference::Light;
        let _ = super::super::run_with(owner.0, &input, |hwnd| {
            assert_eq!(GetForegroundWindow(), before_fg);
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(
                ex & WS_EX_NOACTIVATE.0,
                0,
                "sidecar must be WS_EX_NOACTIVATE"
            );
            let backing = HWND(GetPropW(hwnd, BACKING).0);
            let mut aff = 0;
            GetWindowDisplayAffinity(backing, &mut aff)?;
            assert_eq!(aff, WDA_EXCLUDEFROMCAPTURE.0);

            let mut outer = RECT::default();
            GetWindowRect(hwnd, &mut outer)?;
            let center = WindowFromPoint(POINT {
                x: (outer.left + outer.right) / 2,
                y: (outer.top + outer.bottom) / 2,
            });
            assert_eq!(center, owner.0, "center minimap must remain click-through");

            // Lock via a toolbar click before the taller minimap reply arrives.
            handle_command(hwnd, &input, ID_SC_STICKY as usize);
            input
                .recording
                .minimap
                .replace(Some(crate::long_capture::PanoramicMinimap {
                    detail: None,
                    image: crate::long_capture::SpatialComposite {
                        x: 0,
                        y: 0,
                        width: 80,
                        height: 220,
                        pixels: vec![255; 80 * 220 * 4].into(),
                    },
                    envelope_size: (800, 2200),
                    max_rect: (0, 0, 800, 2200),
                    active_viewport: (0, 2190, 800, 10),
                    coverage_pct: 100,
                    exposure: Default::default(),
                    has_holes: false,
                    sticky_detected: false,
                    loop_closed: false,
                    frame_count: 12345,
                }));
            SetDlgItemTextW(hwnd, 103, w!(""))?;
            super::super::refresh(hwnd);
            samples::check(hwnd, &input, Graphite::Light, "long-panel-light");
            let view = input.recording.nav.viewport.get();
            crate::desktop::modal_shell::bind_profile(
                hwnd,
                neuro_mini_ui::theme::Preference::Dark,
            )?;
            super::super::refresh(hwnd);
            samples::check(hwnd, &input, Graphite::Dark, "long-panel-dark");
            assert_eq!(input.recording.nav.viewport.get(), view);
            let mut after = RECT::default();
            GetWindowRect(hwnd, &mut after)?;
            assert_eq!(after, outer, "toolbar changed the panel placement");
            GetWindowRect(backing, &mut after)?;
            assert_eq!(after, outer, "backing diverged from the input window");
            let hit = input.recording.nav.viewport.get().unwrap();
            assert!(hit.bottom - hit.top >= 20);
            let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
            let rc = RECT {
                left: px(24, dpi),
                top: px(48, dpi) + px(28, dpi) + px(24, dpi),
                right: outer.right - outer.left - px(24, dpi),
                bottom: outer.bottom - outer.top - px(28, dpi) - px(24, dpi),
            };
            let (_, active, _) = geometry(rc, &input).unwrap();
            for x in [active.left - 3, active.right + 2] {
                assert_eq!(
                    WindowFromPoint(POINT {
                        x: outer.left + x,
                        y: outer.top + active.top
                    }),
                    hwnd
                );
            }
            assert_eq!(
                WindowFromPoint(POINT {
                    x: outer.left + rc.left + 1,
                    y: outer.top + rc.top + 1
                }),
                owner.0
            );

            for id in [ID_SC_1D, ID_SC_2D, ID_SC_STICKY, ID_SC_CROP] {
                super::super::super::controls(hwnd, &input, true);
                let ctl = GetDlgItem(Some(hwnd), id)?;
                assert!(
                    windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(ctl).as_bool()
                );
                let mut r = RECT::default();
                GetWindowRect(ctl, &mut r)?;
                let hit = WindowFromPoint(POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                });
                assert_eq!(hit, ctl, "toolbar icon {id} must be clickable");
            }
            PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(2), LPARAM(0))?;
            Ok(())
        })
        .unwrap();
    });
}
