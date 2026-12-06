//! The selector lives on a non-input desktop. The worker's admitted root is
//! an offscreen test-owned window; only its geometry crosses the private pipe.
use super::*;
use otter_runtime::live_source_uia_test_window::Window as Source;
use std::{sync::mpsc, thread};

#[test]
#[ignore = "private geometry child"]
fn worker_entry() {
    crate::capture_uia_probe::run_inherited().unwrap();
}

#[test]
fn owned_list_rows_refine_the_quick_selector_and_crop_current_row() {
    let (send, recv) = mpsc::sync_channel(1);
    let (stop, stopped) = mpsc::channel::<()>();
    let provider = thread::spawn(move || unsafe {
        let _physical = crate::capture_uia_probe::physical_pixels_for_test();
        let window = Source::new();
        let list = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("LISTBOX"),
            None,
            WS_CHILD | WS_VISIBLE,
            8,
            72,
            200,
            72,
            Some(window.hwnd),
            None,
            None,
            None,
        )
        .unwrap();
        // Put more native siblings ahead of the list than the bounded
        // semantic walk can visit. They do not cover the point being tested.
        for _ in 0..72 {
            let sibling = CreateWindowExW(
                Default::default(),
                w!("BUTTON"),
                None,
                WS_CHILD | WS_VISIBLE,
                1,
                1,
                5,
                5,
                Some(window.hwnd),
                None,
                None,
                None,
            )
            .unwrap();
            SetWindowPos(
                sibling,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
            .unwrap();
        }
        let bounds = |h| {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).unwrap();
            r
        };
        let parent = bounds(list);
        let rows = [w!("A"), w!("B")].map(|text| {
            let i = SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as _)));
            assert!(i.0 >= 0);
            let mut r = RECT::default();
            assert_ne!(
                SendMessageW(
                    list,
                    LB_GETITEMRECT,
                    Some(WPARAM(i.0 as usize)),
                    Some(LPARAM((&mut r as *mut RECT) as isize))
                )
                .0,
                -1
            );
            [
                parent.left + r.left,
                parent.top + r.top,
                parent.left + r.right,
                parent.top + r.bottom,
            ]
        });
        send.send((bounds(window.hwnd), window.hwnd.0 as usize, parent, rows))
            .unwrap();
        while matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            Source::pump();
            MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
        }
    });
    let (root, id, parent, rows) = recv.recv().unwrap();
    crate::desktop::workspace_window_fixture::with_private_input_desktop(move || {
        let _physical = crate::capture_uia_probe::physical_pixels_for_test();
        let pt = POINT {
            x: root.left,
            y: root.top,
        };
        let result = select_with(root, vec![root], false, |h| unsafe {
            let state = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const Selection);
            let mut previous = Some(Session::start_selector_fixture_for_test().unwrap());
            {
                let mut hover = state.element.borrow_mut();
                *hover = Hover::with_start(
                    vec![(root, id, std::process::id())],
                    Session::start_selector_fixture_for_test,
                );
                assert!(matches!(hover.session, Err(StartError::Busy)));
            }
            for (i, row) in rows.into_iter().enumerate() {
                let p = LPARAM(((row[1] - pt.y + 4) as isize) << 16 | (row[0] - pt.x + 4) as isize);
                SendMessageW(h, WM_MOUSEMOVE, None, Some(p));
                assert_eq!(
                    state.hover.get(),
                    local(array(root), pt),
                    "immediate fallback"
                );
                if i == 0 {
                    let mut e = state.element.borrow_mut();
                    let request = e
                        .request
                        .expect("a stationary point must arm the retry timer");
                    assert_eq!(e.interval(), SLOT_RETRY_MS);
                    e.since = Instant::now() - Duration::from_secs(3);
                    drop(e);
                    SendMessageW(h, WM_TIMER, Some(WPARAM(TIMER)), None);
                    assert_eq!(state.element.borrow().request, Some(request));
                    assert_eq!(state.hover.get(), local(array(root), pt));
                    // Release the prior slot only after observing contention. No new motion.
                    drop(previous.take());
                }
                let until = Instant::now() + Duration::from_secs(3);
                while state.hover.get() != local(row, pt) {
                    assert!(Instant::now() < until, "current row {i} was never refined");
                    Source::pump();
                    MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
                }
                // A one-pixel move within this UIA row starts a new query.
                // Before the child can reply there must be no root-frame flash.
                SendMessageW(h, WM_MOUSEMOVE, None, Some(LPARAM(p.0 + 1)));
                assert_eq!(state.hover.get(), local(row, pt));
                SendMessageW(h, WM_MOUSEWHEEL, Some(WPARAM(120 << 16)), None);
                assert_eq!(state.hover.get(), local(array(parent), pt));
                SendMessageW(
                    h,
                    WM_MOUSEWHEEL,
                    Some(WPARAM(((-120i16) as u16 as usize) << 16)),
                    None,
                );
                assert_eq!(state.hover.get(), local(row, pt));
                if i == 1 {
                    SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(p));
                    SendMessageW(h, WM_LBUTTONUP, None, Some(p));
                }
            }
        })
        .unwrap()
        .unwrap();
        assert_eq!(array(result), rows[1]);
        let (w, h) = (root.right - root.left, root.bottom - root.top);
        let pixels: Vec<_> = (0..h)
            .flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, 37, 255]))
            .collect();
        let area = local(array(result), pt).unwrap();
        let crop = capture_crop::crop(
            &Image {
                width: w as u32,
                height: h as u32,
                pixels: pixels.into(),
            },
            area,
        )
        .unwrap();
        assert_eq!(
            (crop.width, crop.height),
            (
                (area.right - area.left) as u32,
                (area.bottom - area.top) as u32
            )
        );
        assert_eq!(
            crop.pixels.len(),
            crop.width as usize * crop.height as usize * 4
        );
        for (i, p) in crop.pixels.chunks_exact(4).enumerate() {
            let x = area.left + i as i32 % crop.width as i32;
            let y = area.top + i as i32 / crop.width as i32;
            assert_eq!(p, &[x as u8, y as u8, 37, 255]);
        }
    });
    drop(stop);
    provider.join().unwrap();
}
