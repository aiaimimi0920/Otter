//! Exercise native messages and worker output with private desktop pixels only.
use super::super::super::tests::{hidden, settle};
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};

#[test]
fn long_capture_toolbar_anchors_and_overlaps_context_keys() {
    for dpi in [96, 144, 192] {
        let strip = RECT {
            left: px(97, dpi),
            top: px(40, dpi),
            right: px(337, dpi),
            bottom: px(66, dpi),
        };
        let rects = toolbar_rects(strip, dpi);
        let r = |id| rects.iter().find(|x| x.0 == id).unwrap().1;
        for (i, arrow) in [108, 111, 109, 110].into_iter().enumerate() {
            let button = r(arrow);
            assert_eq!(button.left, strip.left + px(8 + 30 * i as i32, dpi));
            assert_eq!(button.top, px(70, dpi));
            assert_eq!(button.bottom - button.top, px(22, dpi));
            assert_eq!(button.right - button.left, px(26, dpi));
            if i < 3 {
                assert_eq!(r(122 + i as i32), button);
            }
        }
    }
}
#[test]
fn long_capture_drag_eight_handles_cancel_and_finish_exact_crop() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS,
        };
        let input =
            panoramic_ui_tests::panoramic_input(otter_core::wave3_prefs::LongCapturePrefs {
                trim_auto_snap: false,
                ..Default::default()
            });
        let window = hidden(&input);
        let hwnd = window.0;
        input.job.borrow_mut().preview().unwrap();
        settle(hwnd, &input);
        let trim = &input.recording.trim;
        let stage = RECT {
            left: 0,
            top: 0,
            right: 64,
            bottom: 48,
        };
        input.modeless.set(true);
        trim.stage.set(stage);
        input.recording.nav.viewport.set(Some(aa::inset(stage, -6)));
        super::super::keyboard::dispatch_fixture(hwnd, &input, 67);
        assert!(trim.active.get());
        let send = |msg, x: i32, y: i32| {
            SendMessageW(
                hwnd,
                msg,
                Some(WPARAM(usize::from(msg == WM_MOUSEMOVE))),
                Some(LPARAM(((y << 16) | (x & 0xffff)) as isize)),
            );
        };
        for (x, y) in [
            (0, 0),
            (32, 0),
            (64, 0),
            (0, 24),
            (64, 24),
            (0, 48),
            (32, 48),
            (64, 48),
        ] {
            trim.manual.set(Default::default());
            send(WM_LBUTTONDOWN, x, y);
            assert_eq!(GetCapture(), hwnd);
            let (u, v) = (x + (32 - x).signum() * 9, y + (24 - y).signum() * 7);
            send(WM_MOUSEMOVE, u, v);
            send(WM_LBUTTONUP, u, v);
            assert!(GetCapture().is_invalid());
            let (_, _, r) = geometry(stage, &input).unwrap();
            assert_eq!(
                (r.left, r.top, r.right, r.bottom),
                (
                    if x == 0 { 9 } else { 0 },
                    if y == 0 { 7 } else { 0 },
                    if x == 64 { 55 } else { 64 },
                    if y == 48 { 41 } else { 48 }
                ),
                "{x},{y}"
            );
        }
        send(WM_LBUTTONDBLCLK, 55, 20);
        assert!(trim.manual.get().right.is_none());
        assert_eq!(trim.manual.get().bottom, Some(41));
        send(WM_LBUTTONDOWN, 32, 20);
        send(WM_LBUTTONUP, 32, 23);
        let moved = geometry(stage, &input).unwrap().2;
        assert_eq!((moved.top, moved.bottom), (3, 44));
        let initial = trim.manual.get();
        send(WM_LBUTTONDOWN, 0, 20);
        send(WM_MOUSEMOVE, 12, 20);
        super::super::keyboard::dispatch_fixture(hwnd, &input, 27);
        assert!(GetCapture().is_invalid());
        assert_eq!(initial, trim.manual.get());
        let before = GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        for cancel in [WM_CANCELMODE, WM_CAPTURECHANGED, WM_KILLFOCUS] {
            send(WM_LBUTTONDOWN, 0, 20);
            send(WM_MOUSEMOVE, 12, 20);
            assert_ne!(initial, trim.manual.get());
            if cancel == WM_CAPTURECHANGED {
                ReleaseCapture().unwrap();
            } else {
                send(cancel, 0, 0);
            }
            assert!(GetCapture().is_invalid());
            assert_eq!(initial, trim.manual.get());
        }
        assert_eq!(GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), before);
        send(WM_LBUTTONDOWN, 0, 20);
        send(WM_LBUTTONUP, 12, 20);
        handle_command(hwnd, &input, VIEW as usize);
        let (_, _, crop) = geometry(stage, &input).unwrap();
        assert_eq!(crop.left, 12);
        let button = GetDlgItem(Some(hwnd), 1).unwrap();
        SendMessageW(
            hwnd,
            WM_COMMAND,
            Some(WPARAM(1)),
            Some(LPARAM(button.0 as isize)),
        );
        settle(hwnd, &input);
        let output = input.output.take().unwrap();
        assert_eq!(
            (output.width, output.height),
            (
                (crop.right - crop.left) as u32,
                (crop.bottom - crop.top) as u32
            )
        );
    });
}
