//! Hidden recording dialog, real single-worker matching and synthetic current-frame
//! samples. No scrolling, external windows or clipboard access.
use super::*;

#[test]
fn panoramic_wheel_timeout_discards_queued_steps_and_resumes_passive_capture() {
    check_wheel_recovery(true, false);
    check_wheel_recovery(true, true);
}

#[test]
fn panoramic_delayed_scroll_uses_one_wheel_and_never_adds_a_physical_step() {
    check_wheel_recovery(false, false);
    check_wheel_recovery(false, true);
}

fn check_wheel_recovery(timeout: bool, turn: bool) {
    struct DelayedWheel(Arc<AtomicUsize>, bool, bool);
    impl CaptureSource for DelayedWheel {
        fn capture(
            &mut self,
            mode: CaptureMode,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            assert_eq!(mode, CaptureMode::Current);
            Ok(frame(if self.2 { 4 } else { 0 }, 4))
        }
        fn navigate(
            &mut self,
            axis: Axis,
            forward: bool,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            let n = self.0.fetch_add(1, Ordering::AcqRel);
            assert!(forward);
            if self.2 && n == 0 {
                assert_eq!(axis, Axis::Vertical);
                return Ok(frame(0, 4));
            }
            assert_eq!(
                axis,
                if self.2 {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                }
            );
            if !self.1 {
                return Ok(frame(0, if self.2 { 4 } else { 0 }));
            }
            Err(format!(
                "{} (1460)",
                long_capture_source::scroll::DELIVERY_FAILED
            ))
        }
    }
    unsafe {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut input = manual_input();
        let prefs = Default::default();
        input.recording = input.recording.with_panoramic(prefs);
        *input.job.borrow_mut() = SessionJob::start_panoramic_for(
            frame(0, 0),
            DelayedWheel(calls.clone(), timeout, turn),
            prefs,
            OutputTarget::Document,
        )
        .unwrap();
        input.recording.enabled = true;
        input.recording.preview_due.set(false);
        let window = hidden(&input);
        if turn {
            command(window.0, 111);
        }
        let id = if turn { 110 } else { 111 };
        command(window.0, id);
        if timeout {
            command(window.0, id);
        }
        assert!(input.job.borrow().is_pending());
        let initial = input.movement.region();
        let deadline = Instant::now() + Duration::from_secs(5);
        while input.job.borrow().snapshot().frame_count < 2 + usize::from(turn) {
            super::super::super::handle(window.0, WM_TIMER, WPARAM(TIMER), LPARAM(0));
            assert!(input.recording.running(), "wheel stopped the session");
            if !timeout {
                assert_eq!(caption(window.0), tr("long-capture-recording"));
            }
            assert!(Instant::now() < deadline, "passive capture did not resume");
            std::thread::yield_now();
        }
        assert_eq!(
            calls.load(Ordering::Acquire),
            1 + usize::from(turn),
            "must not resend input"
        );
        assert_eq!(input.movement.region(), initial);
        assert_eq!(
            input.job.borrow().snapshot().spatial_position,
            Some((if turn { 4 } else { 0 }, 4))
        );
        assert_eq!(caption(window.0), tr("long-capture-recording"));
    }
}

#[test]
fn axis_change_stops_but_transient_unreliable_frames_keep_recording_without_commit() {
    unsafe {
        for cross_axis in [false, true] {
            let frames = if cross_axis {
                vec![Ok(frame(0, 4)), Ok(frame(4, 4))]
            } else {
                vec![Ok(Frame::new(32, 48, vec![0; 32 * 48 * 4].into()).unwrap())]
            };
            let (input, _) = setup(frames, None);
            let window = hidden(&input);
            hint(window.0, &input);
            pump(window.0, &input);
            assert_eq!(input.recording.running(), !cross_axis);
            assert_eq!(
                input.job.borrow().snapshot().frame_count,
                if cross_axis { 2 } else { 1 }
            );
            command(window.0, 1);
            pump(window.0, &input);
            assert_eq!(
                input.output.borrow().as_ref().unwrap().height,
                if cross_axis { 52 } else { 48 }
            );
        }
    }
}

fn fixed(origin: u32, height: u32) -> Frame {
    let mut bytes = frame_with_height(0, origin, height).bytes().to_vec();
    bytes[..3 * 32 * 4].fill(11);
    bytes[(height as usize - 4) * 32 * 4..].fill(222);
    Frame::new(32, height, bytes.into()).unwrap()
}

fn changed() -> Frame {
    let mut bytes = fixed(12, 48).bytes().to_vec();
    bytes[0] ^= 1;
    Frame::new(32, 48, bytes.into()).unwrap()
}

fn prepared(samples: Vec<Frame>, confirmed: bool) -> (Input, Arc<AtomicUsize>) {
    let (input, calls) =
        setup_with_first(fixed(0, 48), samples.into_iter().map(Ok).collect(), None);
    // Prime the worker before starting the timer, so arbitrary load cannot
    // spend a scripted resample before the test's finish request.
    for origin in [4, 8].into_iter().take(if confirmed { 2 } else { 1 }) {
        input.job.borrow_mut().append(fixed(origin, 48)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let reply = loop {
            if let Some(reply) = input.job.borrow_mut().take_ready() {
                break reply;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert!(matches!(
            reply.completion,
            Completion::Append(Ok(Append::Added { .. }))
        ));
    }
    assert_eq!(
        input.job.borrow().snapshot().confirmed_edges,
        confirmed.then_some((3, 4))
    );
    (input, calls)
}

#[test]
fn recording_realigns_after_a_temporary_bar_change_without_stopping_or_scrolling() {
    unsafe {
        let (input, _) = prepared(vec![changed(), fixed(12, 48)], true);
        let window = hidden(&input);
        hint(window.0, &input);
        pump(window.0, &input);
        assert!(input.recording.running());
        assert_eq!(caption(window.0), tr("long-capture-recording"));
        assert_eq!(input.job.borrow().snapshot().frame_count, 4);
        command(window.0, 1);
        pump(window.0, &input);
        assert_eq!(
            &*input.output.borrow().as_ref().unwrap().pixels,
            fixed(0, 60).bytes()
        );
    }
}

#[test]
fn finish_resamples_transient_edges_and_preserves_every_content_row() {
    unsafe {
        let (input, calls) = prepared(vec![changed(), fixed(12, 48)], true);
        let window = hidden(&input);
        command(window.0, 1);
        pump(window.0, &input);
        assert_eq!(calls.load(Ordering::Acquire), 2);
        let output = input.output.borrow();
        let image = output.as_ref().unwrap();
        assert_eq!((image.width, image.height), (32, 60));
        assert_eq!(&*image.pixels, fixed(0, 60).bytes());
        assert_eq!(input.job.borrow().snapshot().frame_count, 4);
    }
}

#[test]
fn persistent_change_finishes_once_and_never_promotes_unverified_bars() {
    unsafe {
        for confirmed in [true, false] {
            let (input, calls) = prepared(vec![changed()], confirmed);
            let window = hidden(&input);
            command(window.0, 1);
            pump(window.0, &input);
            let sampled = calls.load(Ordering::Acquire);
            assert!((1..=4).contains(&sampled));
            assert!(!input.job.borrow().is_pending());
            let output = input.output.borrow();
            let image = output.as_ref().unwrap();
            let height = if confirmed { 56 } else { 48 };
            assert_eq!((image.width, image.height), (32, height));
            assert_eq!(&*image.pixels, fixed(0, height).bytes());
            assert_eq!(
                input.job.borrow().snapshot().frame_count,
                if confirmed { 3 } else { 1 }
            );
        }
    }
}

#[test]
fn close_or_display_change_cancels_pending_resampling() {
    unsafe {
        for message in [WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED] {
            let (input, calls) = prepared(vec![changed()], true);
            let window = hidden(&input);
            command(window.0, 1);
            // Model a completed capture just before the timer would resample.
            let now = Instant::now() + Duration::from_millis(32);
            assert_eq!(
                input.recording.schedule.borrow_mut().action(now, false),
                Action::Capture
            );
            assert!(completed(
                window.0,
                &input,
                &Completion::Append(Err(crate::long_capture::Error::ChangedEdges))
            ));
            assert_eq!(caption(window.0), tr("long-capture-last-frame"));
            super::super::super::handle(window.0, message, WPARAM(0), LPARAM(0));
            assert!(input.output.borrow().is_none());
            assert!(!input.recording.schedule.borrow().needs_timer(false));
            if message == WM_CLOSE {
                assert_eq!(input.recording.schedule.borrow().phase(), Phase::Cancelled);
            } else {
                assert!(!input.finish.pending());
                command(window.0, 1);
                pump(window.0, &input);
                assert_eq!(
                    &*input.output.borrow().as_ref().unwrap().pixels,
                    fixed(0, 56).bytes()
                );
            }
            assert_eq!(calls.load(Ordering::Acquire), 0);
        }
    }
}
