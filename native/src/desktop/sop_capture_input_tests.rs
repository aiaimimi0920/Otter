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
