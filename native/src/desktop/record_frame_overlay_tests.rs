//! Recording frame resize geometry and capture ownership regressions.
use super::*;
use crate::desktop::{workspace_window_fixture::with_private_input_desktop, Window};

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn narrow_selection_at_monitor_edge_can_expand_without_inverting_resize_bounds() {
    let monitor = rect(-800, -600, 0, 0);
    let selection = rect(-800, -600, -780, -580);
    assert_eq!(apply_resize(selection, monitor, 0, -20, -20), selection);
    assert_eq!(
        apply_resize(selection, monitor, 4, 40, 35),
        rect(-800, -600, -740, -545)
    );
    let across = rect(-820, -620, -810, -610);
    assert_eq!(apply_resize(across, monitor, 0, 20, 20), across);
}

#[test]
fn interrupted_record_frame_drag_cannot_change_capture_region() {
    with_private_input_desktop(|| unsafe {
        let fixture_window = || {
            Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("record frame fixture"),
                    WS_POPUP,
                    -500,
                    -500,
                    20,
                    20,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            )
        };
        let owner = fixture_window();
        let newer = fixture_window();
        for reason in ["capture transfer", "cancel", "recording starts"] {
            let original = rect(-500, -400, -380, -280);
            let frame =
                FrameOverlay::spawn(owner.0, original, rect(-700, -600, 0, 0), true).unwrap();
            let send = |msg, x: isize, y: isize| {
                SendMessageW(frame.hwnd, msg, None, Some(LPARAM(x | (y << 16))))
            };
            send(WM_LBUTTONDOWN, 2, 2);
            assert_eq!(GetCapture(), frame.hwnd, "{reason}: drag never began");
            send(WM_MOUSEMOVE, 5, 6);
            let before = frame.current_rect();
            assert_ne!(before, original, "{reason}: frame never resized");
            match reason {
                "capture transfer" => {
                    SetCapture(newer.0);
                }
                "cancel" => {
                    send(WM_CANCELMODE, 0, 0);
                }
                _ => frame.set_recording_state(true, false),
            }
            assert_ne!(GetCapture(), frame.hwnd, "{reason}: old capture retained");
            SetCapture(newer.0);
            send(WM_MOUSEMOVE, 29, 42);
            send(WM_LBUTTONUP, 29, 42);
            assert_eq!(frame.current_rect(), before, "{reason}: stale resize");
            assert_eq!(GetCapture(), newer.0, "{reason}: newer capture lost");
            ReleaseCapture().unwrap();
        }
    });
}
