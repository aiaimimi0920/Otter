//! Unit tests for realtime element hover refinement, wheel pinning, foreground window preemption,
//! velocity-adaptive dwell sweeps, and outer-border whole-window priority.
use super::*;

#[test]
fn realtime_wheel_then_click_commits_the_displayed_level() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(exercise_wheel);
}

fn exercise_wheel() {
    let root = RECT {
        left: -100,
        top: -20,
        right: 100,
        bottom: 100,
    };
    let leaf = [-96, -16, -80, 0];
    let parent = [-100, -20, -50, 30];
    let result = select_with(root, vec![root], false, |h| unsafe {
        let p = POINT { x: 8, y: 8 };
        let lp = LPARAM(8 | (8 << 16));
        SendMessageW(h, WM_MOUSEMOVE, None, Some(lp));
        let state = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const Selection);
        {
            let mut e = state.element.borrow_mut();
            e.point = Some(p);
            e.hierarchy = Hierarchy::new(array(root), [-92, -12], &[leaf, parent]);
        }
        SendMessageW(h, WM_MOUSEMOVE, None, Some(LPARAM(9 | (8 << 16))));
        assert_eq!(
            state.hover.get(),
            local(leaf, state.origin),
            "a one-pixel jitter cannot publish the root while waiting"
        );
        state.element.borrow_mut().request = Some((
            Request {
                hwnd: 1,
                pid: 1,
                point: [-91, -12],
            },
            array(root),
        ));
        SendMessageW(h, WM_MOUSEWHEEL, Some(WPARAM(120 << 16)), None);
        assert_eq!(state.hover.get(), local(parent, state.origin));
        assert!(
            state.element.borrow().request.is_none(),
            "late refinement must not undo wheel selection"
        );
        SendMessageW(
            h,
            WM_MOUSEWHEEL,
            Some(WPARAM(((-120i16) as u16 as usize) << 16)),
            None,
        );
        assert_eq!(state.hover.get(), local(leaf, state.origin));
        SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(lp));
        SendMessageW(h, WM_LBUTTONUP, None, Some(lp));
    })
    .unwrap()
    .unwrap();
    assert_eq!(array(result), leaf);
    let pixels: Vec<u8> = (0..120u8)
        .flat_map(|y| (0..200u8).flat_map(move |x| [x, y, 17, 255]))
        .collect();
    let image = Image {
        width: 200,
        height: 120,
        pixels: pixels.into(),
    };
    let crop = capture_crop::crop(
        &image,
        local(
            array(result),
            POINT {
                x: root.left,
                y: root.top,
            },
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!((crop.width, crop.height), (16, 16));
    for (i, p) in crop.pixels.chunks_exact(4).enumerate() {
        assert_eq!(p, &[4 + (i % 16) as u8, 4 + (i / 16) as u8, 17, 255]);
    }
}

#[test]
fn overlapping_foreground_window_replaces_retained_background_control() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(
        exercise_foreground_switch,
    );
}

fn exercise_foreground_switch() {
    let root = RECT {
        left: -100,
        top: -20,
        right: 200,
        bottom: 180,
    };
    let background = RECT {
        left: -90,
        top: -10,
        right: 190,
        bottom: 170,
    };
    let foreground = RECT {
        left: 10,
        top: 40,
        right: 90,
        bottom: 100,
    };
    let panel = [-70, 10, 150, 130];
    let result = select_with(root, vec![foreground, background], false, |h| unsafe {
        let bg_point = LPARAM(45 | (45 << 16));
        SendMessageW(h, WM_MOUSEMOVE, None, Some(bg_point));
        let state = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const Selection);
        {
            let mut e = state.element.borrow_mut();
            e.candidates = vec![(foreground, 1, 100), (background, 2, 100)];
            e.owner = Some(2);
            e.hierarchy = Hierarchy::new(array(background), [-55, 25], &[panel]);
        }
        SendMessageW(h, WM_MOUSEMOVE, None, Some(LPARAM(46 | (45 << 16))));
        assert_eq!(
            state.hover.get(),
            local(panel, state.origin),
            "moving inside the same background control keeps it retained"
        );
        // Move into the foreground window sitting inside `panel` bounds.
        let fg_point = LPARAM(120 | (80 << 16));
        SendMessageW(h, WM_MOUSEMOVE, None, Some(fg_point));
        assert_eq!(
            state.hover.get(),
            local(array(foreground), state.origin),
            "entering an overlapping foreground window must drop the obscured control"
        );
        assert!(!state.element.borrow().recognizes(
            POINT { x: 120, y: 80 },
            state.origin,
            local(array(foreground), state.origin),
        ));
        SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(fg_point));
        SendMessageW(h, WM_LBUTTONUP, None, Some(fg_point));
    })
    .unwrap()
    .unwrap();
    assert_eq!(result, foreground);
}

#[test]
fn velocity_sweep_and_outer_border_heuristics_balance_precision_and_whole_window() {
    let now = Instant::now();
    let p0 = POINT { x: 100, y: 100 };
    // Gentle 6px hand deceleration over 30ms (~200 px/s) is NOT a fast sweep.
    assert!(!is_fast_sweep(
        Some((p0, now - Duration::from_millis(30))),
        POINT { x: 106, y: 102 },
        now
    ));
    // Rapid 20px flick over 16ms (~1250 px/s) IS a fast sweep.
    assert!(is_fast_sweep(
        Some((p0, now - Duration::from_millis(16))),
        POINT { x: 120, y: 100 },
        now
    ));
    // Large window border triggers whole-window priority; interior does not.
    let large = [0, 0, 800, 600];
    assert!(on_window_outer_border(large, 3, 200));
    assert!(on_window_outer_border(large, 796, 200));
    assert!(!on_window_outer_border(large, 40, 200));
    // Small windows below 240x160 never suppress sub-element probing.
    assert!(!on_window_outer_border([0, 0, 200, 120], 2, 2));
}
