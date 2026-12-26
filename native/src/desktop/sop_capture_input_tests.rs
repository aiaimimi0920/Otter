//! Exercise the actual admission channel without installing a global hook or capturing the desktop.
use super::*;

fn fixture(capacity: usize) -> (Input, mpsc::Receiver<ClickEvent>, Hit) {
    let (tx, rx) = mpsc::sync_channel(capacity);
    let scope = Scope::Region(RECT {
        left: -500,
        top: 0,
        right: 200,
        bottom: 500,
    });
    let input = Input::new(tx, scope, StepCropMode::Focus, HWND::default());
    let hit = Hit {
        pt: POINT { x: -100, y: 24 },
        hwnd: HWND(1usize as *mut _),
        pid: 1,
        ms: 200,
    };
    (input, rx, hit)
}

#[test]
fn sop_auto_mask_is_frozen_for_each_click_and_manual_snap() {
    let (mut input, rx, hit) = fixture(8);
    for (manual, enabled) in [(false, false), (false, true), (true, true), (true, false)] {
        input.auto_mask = enabled;
        let _press = input.enqueue(hit, manual).unwrap();
        input.auto_mask = !enabled;
        assert_eq!(rx.try_recv().unwrap().auto_mask, enabled);
    }
}

#[test]
fn sop_debounce_preserves_distinct_clicks_and_discards_drags() {
    let (mut input, rx, first) = fixture(8);
    input.down = input.enqueue(first, false);
    let drag = rx.try_recv().unwrap();
    input.release_or_move(WM_MOUSEMOVE, POINT { x: -105, y: 24 });
    input.release_or_move(WM_LBUTTONUP, first.pt);
    assert_eq!(
        drag.release.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    );
    assert_eq!(input.pending, 0);
    assert!(input.last.is_none());

    for (name, hit, manual, expected) in [
        ("first", first, false, true),
        (
            "double click",
            Hit {
                ms: 210,
                pt: POINT { x: -97, y: 22 },
                ..first
            },
            false,
            false,
        ),
        (
            "other location",
            Hit {
                ms: 220,
                pt: POINT { x: -93, y: 24 },
                ..first
            },
            false,
            true,
        ),
        ("back", Hit { ms: 230, ..first }, false, true),
        (
            "other window",
            Hit {
                ms: 240,
                hwnd: HWND(2usize as *mut _),
                ..first
            },
            false,
            true,
        ),
        (
            "reused hwnd",
            Hit {
                ms: 250,
                pid: 2,
                hwnd: HWND(2usize as *mut _),
                ..first
            },
            false,
            true,
        ),
        (
            "manual snap",
            Hit {
                ms: 260,
                pid: 2,
                hwnd: HWND(2usize as *mut _),
                ..first
            },
            true,
            true,
        ),
        (
            "after interval",
            Hit {
                ms: 510,
                pid: 2,
                hwnd: HWND(2usize as *mut _),
                ..first
            },
            false,
            true,
        ),
    ] {
        let previous = input.pending;
        input.down = input.enqueue(hit, manual);
        input.release_or_move(WM_LBUTTONUP, hit.pt);
        assert_eq!(input.pending, previous + usize::from(expected), "{name}");
        if expected {
            let event = rx.try_recv().expect(name);
            assert_eq!(
                (event.hwnd, event.pid, event.pt),
                (hit.hwnd.0 as usize, hit.pid, hit.pt),
                "{name}"
            );
            assert_eq!(event.release.try_recv(), Ok(()), "{name}");
        }
        assert!(
            matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)),
            "{name}"
        );
    }
}

#[test]
fn sop_queue_and_last_slot_never_report_uncommitted_steps() {
    let (mut input, rx, hit) = fixture(1);
    let first = input.enqueue(hit, false).unwrap();
    input.commit(first);
    assert!(input.enqueue(hit, true).is_none());
    assert_eq!(input.notice.take(), Some(Notice::Busy));
    assert_eq!(input.pending, 1);
    assert_eq!(rx.try_recv().unwrap().release.try_recv(), Ok(()));
    input.count = MAX_SOP_STEPS - 1;
    assert!(input.enqueue(hit, true).is_none());
    assert_eq!(input.pending, 1);
    assert_eq!(input.notice.take(), Some(Notice::Busy));
    // The failed worker reply releases the last slot, but never increments the real count.
    input.pending = 0;
    let retry = input.enqueue(hit, true).unwrap();
    drop(rx.try_recv().unwrap());
    input.commit(retry);
    assert_eq!(input.notice, Some(Notice::Target));
    assert_eq!((input.pending, input.count), (0, MAX_SOP_STEPS - 1));
}

#[test]
fn sop_click_and_manual_snap_save_without_geometry_but_reject_a_changed_target() {
    use crate::desktop::{
        image::Image, sop_capture_session::WorkerEvent, sop_capture_worker,
        workspace_window_fixture::with_private_input_desktop,
    };
    use std::{fs, path::PathBuf};
    use windows::{core::w, Win32::System::Com::CoCreateGuid};

    struct Fixture(HWND, PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0).unwrap() };
            fs::remove_dir_all(crate::temp_root::fixture_directory(&self.1)).unwrap();
        }
    }
    with_private_input_desktop(|| unsafe {
        let hwnd = CreateWindowExW(
            // Static text can be transparent to WindowFromPoint. Use a real hit target.
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("BUTTON"),
            w!("Open next page"),
            WS_POPUP | WS_VISIBLE,
            32,
            32,
            160,
            120,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let root = crate::test_temp_root().join(format!("sop-click-{:?}", CoCreateGuid().unwrap()));
        fs::create_dir(&root).unwrap();
        let fixture = Fixture(hwnd, root);
        let target = otter_runtime::live_window_target::Target::bind(hwnd).unwrap();
        let rect = target.frame_bounds().unwrap();
        let (events, rx) = mpsc::sync_channel(8);
        let mut input = Input::new(
            events,
            Scope::Window(target),
            StepCropMode::Focus,
            HWND::default(),
        );
        let pt = POINT {
            x: rect.left + 24,
            y: rect.top + 19,
        };
        assert_eq!(WindowFromPoint(pt), hwnd);
        let hit = input.target(pt).expect("selected button hit");
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let before = crate::desktop::capture::synthetic(width, height, |dc| {
            SendMessageW(
                hwnd,
                WM_PRINTCLIENT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(PRF_CLIENT as isize)),
            );
            windows::Win32::Graphics::Gdi::SetPixelV(dc, 24, 19, COLORREF(0x000000ff)).ok()
        })
        .unwrap();
        let blank = |color: u8| Image {
            width: width as u32,
            height: height as u32,
            pixels: [color, color, color, 255]
                .repeat((width * height) as usize)
                .into(),
        };
        input.feed.seed(rect, before.clone());
        input.down = input.enqueue(hit, false);
        // The destination replaces the page before mouse-up. Delay the entire encoder
        // until even a second navigation has happened. Each event owns its old pixels.
        input.feed.seed(rect, blank(255));
        input.release_or_move(WM_LBUTTONUP, pt);
        input.scope = Scope::Region(rect);
        input.feed.select(Some(input.scope.clone()));
        let second = Hit {
            ms: hit.ms + 300,
            ..hit
        };
        input.feed.seed(rect, blank(40));
        input.down = input.enqueue(second, false);
        input.feed.seed(rect, blank(0));
        input.release_or_move(WM_LBUTTONUP, pt);
        input.feed.select(None);
        input.feed.select(Some(input.scope.clone()));
        input.down = input.enqueue(
            Hit {
                ms: hit.ms + 600,
                ..hit
            },
            false,
        );
        input.feed.seed(rect, blank(255));
        input.release_or_move(WM_LBUTTONUP, pt);
        input.paused = true;
        input.feed.select(None);
        input.snap();
        let stale = input.enqueue(Hit { pid: 0, ..hit }, true).unwrap();
        input.commit(stale);
        input.paused = false;
        input.feed.select(Some(input.scope.clone()));
        input.feed.seed(rect, blank(100));
        input.down = Some(
            input
                .enqueue(
                    Hit {
                        ms: hit.ms + 1000,
                        ..hit
                    },
                    false,
                )
                .unwrap(),
        );
        input.release_or_move(WM_MOUSEMOVE, POINT { x: pt.x + 10, ..pt });
        drop(input);

        // Real target checks, mouse-up commits, PNG staging and worker replies. Only the
        // readback is synthetic: do not open the screen DC or depend on an installed provider.
        let (tx, replies) = mpsc::sync_channel(8);
        sop_capture_worker::record(
            rx,
            tx,
            Default::default(),
            fixture.1.clone(),
            false,
            || None,
            |scope, _, (width, height), _| {
                assert!(
                    matches!(scope, Scope::Region(_)),
                    "must not recapture the page after click"
                );
                Ok(Image {
                    width,
                    height,
                    pixels: [80, 80, 80, 255].repeat((width * height) as usize).into(),
                })
            },
        );
        for (name, expected) in [
            ("step-01.png", before),
            ("step-02.png", blank(40)),
            ("step-03.png", blank(80)),
        ] {
            if name == "step-03.png" {
                assert!(matches!(
                    replies.try_recv(),
                    Ok(WorkerEvent::Skipped(Notice::Warmup))
                ));
            }
            let WorkerEvent::StepAdded {
                title,
                original_title,
                frame_ref,
                click_pt,
                frame_size,
                control_box,
                crop,
                masks,
                auto_mask,
            } = replies.try_recv().unwrap()
            else {
                panic!("skipped {name} without UIA")
            };
            assert_eq!(frame_ref, name);
            assert_eq!(masks, Some(Vec::new()));
            assert!(!auto_mask);
            assert_eq!(original_title, None);
            assert_eq!(click_pt, (24, 19));
            // WM_PRINTCLIENT may include the button's inner border depending on
            // the Windows theme. Only the frozen first frame can yield a label.
            let visual =
                otter_core::sop_document::visual_control(&expected.pixels, frame_size, click_pt);
            assert_eq!(control_box, visual);
            if name == "step-01.png" && visual.is_some() {
                assert!(!title.trim().is_empty());
            } else {
                assert_eq!(title, crate::ui_text::text("sop-step-fallback"));
                assert_eq!(control_box, None);
            }
            assert_eq!(crop, StepCropMode::Focus);
            let saved = crate::capture_history::originals::decode_png(
                &fs::read(fixture.1.join(name)).unwrap(),
            )
            .unwrap();
            assert_eq!(frame_size, (saved.width, saved.height));
            assert_eq!(frame_size, (expected.width, expected.height));
            assert!(*saved.pixels == *expected.pixels, "wrong page: {name}");
        }
        assert!(matches!(
            replies.try_recv(),
            Ok(WorkerEvent::Skipped(Notice::Target))
        ));
        assert!(matches!(
            replies.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert_eq!(fs::read_dir(&fixture.1).unwrap().count(), 3);
    });
}
