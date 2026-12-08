//! Unit and HWND geometry tests for `crop_window`: negative-monitor crop anchors, swapchain
//! caps, side preview placement, center-anchored 90-degree pin rotation, and outward reframe undo.
use super::*;

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn crop_reset_and_repeat_keep_negative_monitor_source_anchor() {
    let full = rect(0.0, 0.0, 400.0, 200.0);
    let crop = rect(100.0, 50.0, 200.0, 100.0);
    for scale in [0.5, 1.0, 1.5, 2.0] {
        let original = PinRect {
            x: -1000,
            y: -200,
            width: (400.0 * scale) as u32,
            height: (200.0 * scale) as u32,
        };
        let first = placement(original, full, crop, scale).unwrap();
        assert_eq!(first.x, original.x + (100.0 * scale) as i32);
        assert_eq!(first.y, original.y + (50.0 * scale) as i32);
        assert_eq!(placement(first, crop, full, scale), Some(original));
        let next = rect(120.0, 60.0, 100.0, 50.0);
        let second = placement(first, crop, next, scale).unwrap();
        assert_eq!(placement(second, next, full, scale), Some(original));
    }
}

#[test]
fn reset_large_image_and_rotate_placement_obey_swapchain_budget_and_center_anchor() {
    let window = PinRect {
        x: 300,
        y: 200,
        width: 200,
        height: 100,
    };
    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let rotated = rotate_window_placement(window, (100, 200), 1.0, work).unwrap();
    assert_eq!((rotated.width, rotated.height), (100, 200));
    let old_cx = window.x + window.width as i32 / 2;
    let old_cy = window.y + window.height as i32 / 2;
    let new_cx = rotated.x + rotated.width as i32 / 2;
    let new_cy = rotated.y + rotated.height as i32 / 2;
    assert!((new_cx - old_cx).abs() <= 1 && (new_cy - old_cy).abs() <= 1);

    let small = rect(500.0, 200.0, 400.0, 300.0);
    let large = rect(0.0, 0.0, 16000.0, 12000.0);
    let restored = placement(window, small, large, 2.0).unwrap();
    assert!(restored.width <= 8192 && restored.height <= 8192);
    assert!(u64::from(restored.width) * u64::from(restored.height) <= 16_777_216);
    let huge_rot = rotate_window_placement(window, (12000, 16000), 2.0, work).unwrap();
    assert!(huge_rot.width <= 8192 && huge_rot.height <= 8192);
    assert!(u64::from(huge_rot.width) * u64::from(huge_rot.height) <= 16_777_216);
    assert!(placement(window, small, large, f64::NAN).is_none());
    assert!(rotate_window_placement(window, (0, 100), 1.0, work).is_none());
}

#[test]
fn preview_negative_monitor_flip_and_unavailable_sides_never_overlap_or_escape() {
    let work = RECT {
        left: -1920,
        top: -1080,
        right: 0,
        bottom: 0,
    };
    let pin = RECT {
        left: -300,
        top: -500,
        right: -40,
        bottom: -300,
    };
    for dpi in [96, 144, 192] {
        let p = preview_placement(pin, work, (800, 600), 1.3, dpi).unwrap();
        assert_eq!(pin.left - p.right, 12 * dpi as i32 / 96);
        assert!(p.left >= work.left && p.top >= work.top && p.bottom <= work.bottom);
    }
    assert!(preview_placement(work, work, (10, 10), 1.0, 96).is_none());
    assert!(preview_placement(
        RECT {
            left: -2500,
            right: -2400,
            ..pin
        },
        work,
        (10, 10),
        1.0,
        96
    )
    .is_none());
}

#[test]
fn fractional_rect_strip_reframe_and_rotate_history_restore_exact_physical_frames() {
    use crate::{
        desktop::{document_window::DocumentWindow, image::Image, workspace_window_fixture},
        editor_strip::{StripFill, StripOp},
        raster_reframe::IntRect,
        raster_rotate90::Turn90,
        raster_strip::Axis,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    struct Keys([u8; 256]);
    impl Drop for Keys {
        fn drop(&mut self) {
            unsafe {
                SetKeyboardState(&self.0).unwrap();
            }
        }
    }
    unsafe {
        let mut old_keys = Keys([0; 256]);
        GetKeyboardState(&mut old_keys.0).unwrap();
        let state = State::new(
            Some(Image {
                width: 200,
                height: 100,
                pixels: vec![255; 200 * 100 * 4].into(),
            }),
            true,
        )
        .unwrap();
        let doc = DocumentWindow::create_at(
            workspace_window_fixture::register(),
            state,
            PinRect {
                x: 300,
                y: 220,
                width: 200,
                height: 100,
            },
        )
        .unwrap();
        let (hwnd, state) = (doc.window.0, &doc.state);
        let get = || {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).unwrap();
            r
        };
        let f0 = get();

        let do_reframe = |left: i32, top: i32, right: i32, bottom: i32| {
            let mut c = state.canvas.borrow_mut();
            let ir = IntRect {
                left,
                top,
                right,
                bottom,
            };
            let plan = c
                .editor
                .prepare_reframe(ir, StripFill::Sampled)
                .unwrap()
                .unwrap()
                .compute(|| false)
                .unwrap();
            assert!(c.editor.commit_reframe(plan).unwrap());
            c.sync_raster_source();
            drop(c);
            sync_reframed(hwnd, state, (left, top)).unwrap();
        };

        // 1. Outward left expansion by -60 px: left edge grows left by 60, right edge stays anchored!
        do_reframe(-60, 0, 200, 100);
        let f1 = get();
        assert_eq!(
            (f1.left, f1.right, f1.bottom - f1.top),
            (f0.left - 60, f0.right, 100)
        );

        // 2. Rotate 90 CW (260x100 -> 100x260) around screen center (cx error <= 1 px)
        {
            let mut c = state.canvas.borrow_mut();
            let plan = c
                .editor
                .prepare_rotate90(Turn90::Clockwise, |_| unreachable!())
                .unwrap()
                .unwrap()
                .compute(|| false)
                .unwrap();
            assert!(c.editor.commit_rotate90(plan).unwrap());
            c.sync_raster_source();
        }
        sync_rotated(hwnd, state).unwrap();
        let f2 = get();
        assert_eq!((f2.right - f2.left, f2.bottom - f2.top), (100, 260));
        assert!(((f2.left + f2.right) / 2 - (f1.left + f1.right) / 2).abs() <= 1);
        assert!(((f2.top + f2.bottom) / 2 - (f1.top + f1.bottom) / 2).abs() <= 1);

        // 3. StripCut on rotated 100x260 keeps top-left fixed
        {
            let mut c = state.canvas.borrow_mut();
            let cut = StripOp::Cut {
                axis: Axis::Horizontal,
                start: 20,
                end: 60,
                seam_hint: false,
            };
            let plan = c
                .editor
                .prepare_strip(cut)
                .unwrap()
                .unwrap()
                .compute(|| false)
                .unwrap();
            assert!(c.editor.commit_strip(plan).unwrap());
            c.sync_raster_source();
        }
        sync(hwnd, state).unwrap();
        let f3 = get();
        assert_eq!(
            (f3.left, f3.top, f3.bottom - f3.top),
            (f2.left, f2.top, 220)
        );

        // 4. Ctrl+Z and Ctrl+Y step across all 3 transactions and restore exact physical frames
        let frames = [f0, f1, f2, f3];
        let mut keys = [0; 256];
        keys[VK_CONTROL.0 as usize] = 0x80;
        SetKeyboardState(&keys).unwrap();
        for expected in frames[..3].iter().rev() {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x5A)), Some(LPARAM(0)));
            assert_eq!(&get(), expected);
        }
        for expected in &frames[1..] {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x59)), Some(LPARAM(0)));
            assert_eq!(&get(), expected);
        }

        // 5. Same-size mixed expand+crop (-15..85 on 100x220 = 100x220) restores exact X on Undo & Redo!
        do_reframe(-15, 0, 85, 220);
        let f4 = get();
        assert_eq!((f4.left, f4.right - f4.left), (f3.left - 15, 100));
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x5A)), Some(LPARAM(0)));
        assert_eq!(get(), f3);
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x59)), Some(LPARAM(0)));
        assert_eq!(get(), f4);
    }

    // 6. Partially offscreen wide pin rotated tall retains >= 48 px inside monitor work area.
    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let off = PinRect {
        x: -340,
        y: 120,
        width: 400,
        height: 100,
    };
    let clamped = rotate_window_placement(off, (100, 400), 1.0, work).unwrap();
    assert!(clamped.x + clamped.width as i32 >= work.left + 48);
}
