//! Timer and docking contracts without a compositor, wall-clock waits or cursor movement.
use super::*;
use windows::core::w;
const WORK: PinRect = PinRect {
    x: 0,
    y: 0,
    width: 1920,
    height: 1040,
};
const PIN: PinRect = PinRect {
    x: 0,
    y: 100,
    width: 400,
    height: 200,
};
fn docked() -> Motion {
    Motion {
        docked: Some(Docked::new(Edge::Left, PIN, WORK)),
        ..Default::default()
    }
}
#[test]
fn shared_snap_respects_scroll_threshold_and_clears_old_dock_on_rejection() {
    let monitors = [MonitorWork {
        monitor: PinRect {
            height: 1080,
            ..WORK
        },
        work: WORK,
    }];
    for (long, visible, expected) in [(false, 192, true), (true, 192, false), (true, 191, true)] {
        let mut model = docked();
        let result = model.snap(
            &monitors,
            PinRect {
                x: visible - 400,
                ..PIN
            },
            DragSignal::default(),
            EdgeHidePrefs::default(),
            96,
            long,
        );
        assert_eq!(
            result,
            expected.then_some(PinRect { x: -400, ..PIN }),
            "long={long} visible={visible}"
        );
        assert_eq!(model.docked.map(|d| d.expanded), expected.then_some(PIN));
    }
}
#[test]
fn hover_waits_for_grace_and_keeps_open_until_cursor_and_tools_leave() {
    let mut model = docked();
    let now = Instant::now();
    let (off, expanded) = model.reveal(false, now).unwrap();
    assert_eq!(expanded, PIN);
    assert_eq!(
        model.retract(now + Duration::from_millis(319), |_| panic!(
            "sampled too early"
        )),
        None
    );
    let ready = now + Duration::from_millis(320);
    assert_eq!(
        model.retract(ready, |d| d.in_corridor(POINT { x: 1, y: 110 }, 96)),
        None
    );
    assert!(!model.docked.unwrap().collapsed());
    assert_eq!(model.retract(ready, |_| false), Some(off));
    assert!(model.docked.unwrap().collapsed());
    assert_eq!(model.retract(ready, |_| false), None);
    assert_eq!(model.clear(), Some(PIN));
    assert_eq!(model.reveal(true, ready), None);
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
#[test]
fn slide_ends_once_and_interrupted_undock_preserves_restore_position() {
    unsafe {
        let win = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                -900,
                -900,
                80,
                60,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let hwnd = win.0;
        let mut model = docked();
        let off = model.docked.unwrap().offscreen();
        for timer in [0x4FA8, 0x5750] {
            model = docked();
            assert!(model.start(hwnd, timer, PIN, off, true));
            let start = model.anim.unwrap().started;
            assert_eq!(model.tick(hwnd, timer, start), Some((PIN, false)));
            assert!(model.animating());
            let end = start + Duration::from_millis(130);
            assert_eq!(model.tick(hwnd, timer, end), Some((off, true)));
            assert_eq!(model.tick(hwnd, timer, end), None);
            assert!(!model.animating());
            assert_eq!(model.reveal(true, end), Some((off, PIN)));
            assert!(model.docked.is_none());
            assert!(model.start(hwnd, timer, off, PIN, false));
            assert_eq!(model.clear(), Some(PIN));
            assert_eq!(model.tick(hwnd, timer, end), None);
            assert_eq!(model.clear(), None);
            assert!(!model.start(hwnd, timer, PIN, PIN, false));
        }
    }
}
