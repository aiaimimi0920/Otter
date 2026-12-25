use super::*;
use crate::long_capture::{CaptureMode, CaptureSource, Frame, Session};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
fn frame() -> Frame {
    Frame::new(
        4,
        16,
        (0..16).flat_map(|y| vec![y; 16]).collect::<Vec<_>>().into(),
    )
    .unwrap()
}
struct Source {
    scroll: bool,
    fail: Arc<AtomicBool>,
    commits: Arc<Mutex<Vec<bool>>>,
}
impl CaptureSource for Source {
    fn can_scroll(&self) -> bool {
        self.scroll
    }
    fn can_move(&self) -> bool {
        true
    }
    fn capture(&mut self, _: CaptureMode, _: &AtomicBool) -> std::result::Result<Frame, String> {
        Ok(frame())
    }
    fn prepare_move(
        &mut self,
        movement: (i32, i32),
        _: &AtomicBool,
    ) -> std::result::Result<Frame, String> {
        assert_eq!(movement.1, 0);
        if self.fail.load(Ordering::Acquire) {
            Err("fixture".into())
        } else {
            Ok(frame())
        }
    }
    fn finish_move(&mut self, accepted: bool) {
        if accepted {
            self.scroll = false;
        }
        self.commits.lock().unwrap().push(accepted);
    }
}
#[test]
fn hidden_move_commits_ui_reference_only_after_acceptance_and_refreshes_preview() {
    unsafe {
        let input = super::super::tests::input();
        let fail = Arc::new(AtomicBool::new(false));
        let commits = Arc::new(Mutex::new(Vec::new()));
        let session = Session::new(
            Axis::Vertical,
            frame(),
            MatchOptions {
                minimum_overlap: 8,
                maximum_shift: 8,
                maximum_mean_error: 3.0,
            },
        )
        .unwrap();
        *input.job.borrow_mut() = SessionJob::start_with_source(
            session,
            Source {
                scroll: true,
                fail: fail.clone(),
                commits: commits.clone(),
            },
        )
        .unwrap();
        let window = super::super::tests::hidden(&input);
        assert!(input.job.borrow().can_scroll());
        *input.outline.borrow_mut() = Some(
            super::super::outline::Outline::new(window.0, input.movement.region(), false, false)
                .unwrap(),
        );
        let desktop = Region {
            left: 0,
            top: 0,
            width: 1000,
            height: 1000,
        };
        dispatch_with(window.0, &input, 110, desktop);
        assert_eq!(input.movement.region.get().left, 0);
        assert!(input.movement.pending.get().is_some());
        dispatch_with(window.0, &input, 110, desktop); // Direct commands while in flight must not queue a second movement.
        super::super::tests::settle(window.0, &input);
        assert!(!input.job.borrow().can_scroll());
        assert_eq!(
            input.job.borrow_mut().scroll_capture(true),
            Err(crate::long_capture::DispatchError::Unavailable)
        );
        for id in [105, 106, 107] {
            assert!(
                !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                    GetDlgItem(Some(window.0), id).unwrap()
                )
                .as_bool()
            );
        }
        assert!(input.job.borrow().can_move());
        let mut label = [0u16; 64];
        let length = GetDlgItemTextW(window.0, 103, &mut label);
        assert_eq!(
            String::from_utf16_lossy(&label[..length as usize]),
            crate::ui_text::format(
                "long-capture-frame-count-manual",
                &[("count", input.job.borrow().snapshot().frame_count.into()),]
            )
        );
        assert_eq!(input.movement.region.get().left, 1);
        assert!(input.movement.pending.get().is_none());
        assert_eq!(
            input.preview.borrow().as_ref().map(|p| (p.width, p.height)),
            Some((5, 16))
        );
        assert_eq!(*commits.lock().unwrap(), [true]);
        fail.store(true, Ordering::Release);
        dispatch_with(window.0, &input, 109, desktop);
        super::super::tests::settle(window.0, &input);
        assert_eq!(input.movement.region.get().left, 1);
        assert!(input.movement.pending.get().is_none());
        assert_eq!(*commits.lock().unwrap(), [true, false]);
        input
            .automatic
            .borrow_mut()
            .start(std::time::Instant::now());
        dispatch_with(window.0, &input, 110, desktop);
        assert!(!input.job.borrow().is_pending());
        input.automatic.borrow_mut().stop();
    }
}
#[test]
fn move_steps_are_overlapping_bounded_and_clamped_at_negative_desktop_edges() {
    let desktop = Region {
        left: -500,
        top: -500,
        width: 1500,
        height: 1500,
    };
    let region = Region {
        left: -490,
        top: -490,
        width: 400,
        height: 100,
    };
    assert_eq!(candidate(region, 110, desktop).unwrap().1, 64);
    assert_eq!(candidate(region, 111, desktop).unwrap().2, 20);
    assert_eq!(candidate(region, 109, desktop).unwrap().1, -10);
    assert_eq!(candidate(region, 108, desktop).unwrap().2, -10);
    assert_eq!(
        planned_step(region, 110, desktop, true, true).unwrap().1,
        32
    );
    assert_eq!(
        planned_step(region, 111, desktop, true, true).unwrap().2,
        10
    );
    assert_eq!(
        planned_step(region, 109, desktop, true, true).unwrap().1,
        -10
    );
    // A wheel-confirmed pan should not leave a short footer behind, even
    // when there is only one drag notch left to consume.
    for (height, remaining, expected) in [
        (845, 124, 124),
        (517, 172, 172),
        (517, 173, 64),
        (845, 193, 64),
        (845, 1, 1),
        (100, 28, 20),
    ] {
        let crop = Region {
            top: 1000 - height - remaining,
            height,
            ..region
        };
        let (next, dx, dy) = bounded_step(crop, 111, desktop, true).unwrap();
        assert_eq!((dx, dy), (0, expected), "{height} with {remaining} left");
        assert_eq!(
            candidate(crop, 111, desktop).unwrap().2,
            (height / 5).min(64).min(remaining)
        );
        assert_eq!(next.top + next.height, 1000 - remaining + expected);
        if expected == remaining {
            assert!(bounded_step(next, 111, desktop, true).is_none());
        }
    }
    for (id, x, y, dx, dy) in [
        (108, -490, -501, 0, 0),
        (109, -490, -501, 0, 0),
        (111, 601, 899, 0, 0),
        (110, 599, 899, 1, 0),
        (111, 599, 899, 0, 1),
    ] {
        let result = candidate(
            Region {
                left: x,
                top: y,
                ..region
            },
            id,
            desktop,
        );
        assert_eq!(
            result.map(|(_, x, y)| (x, y)),
            ((dx, dy) != (0, 0)).then_some((dx, dy)),
            "command {id} at {x},{y}"
        );
    }
    assert!(candidate(
        Region {
            left: -500,
            ..region
        },
        109,
        desktop
    )
    .is_none());
    assert!(candidate(Region { width: 1, ..region }, 110, desktop).is_none());
    assert!(candidate(region, 999, desktop).is_none());
    assert!(candidate(
        region,
        110,
        Region {
            width: 1,
            ..desktop
        }
    )
    .is_none());
}
#[test]
fn unsupported_source_disables_all_movement_controls() {
    unsafe {
        let input = super::super::tests::input();
        let window = super::super::tests::hidden(&input);
        for id in 108..=111 {
            assert!(
                !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                    GetDlgItem(Some(window.0), id).unwrap()
                )
                .as_bool()
            );
        }
    }
}
