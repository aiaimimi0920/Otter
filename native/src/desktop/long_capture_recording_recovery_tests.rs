//! Hidden recording dialog, real single-worker matching and synthetic current-frame
//! samples. No scrolling, external windows or clipboard access.
use super::*;

#[test]
fn panoramic_capacity_stops_sampling_and_keeps_the_last_trusted_pixels() {
    use crate::long_capture::Error;
    unsafe {
        for error in [Error::InputLimit, Error::FrameLimit, Error::OutputLimit] {
            for finishing in [false, true] {
                let mut input = manual_input();
                let calls = Arc::new(AtomicUsize::new(0));
                let first = frame(0, 0);
                input.recording = input.recording.with_panoramic(Default::default());
                input.recording.enabled = true;
                *input.job.borrow_mut() = SessionJob::start_panoramic_for(
                    first.clone(),
                    Source {
                        frames: Default::default(),
                        last: first.clone(),
                        calls: calls.clone(),
                        gate: None,
                    },
                    Default::default(),
                    OutputTarget::Document,
                )
                .unwrap();
                let window = hidden(&input);
                if finishing {
                    command(window.0, 1);
                    assert!(input.finish.pending());
                }
                let reply = Completion::SpatialAppend(Err(error.clone()));
                let handled = completed(window.0, &input, &reply);
                assert!(handled, "{error:?} finishing={finishing}");
                super::super::super::finish::completed(&input, &reply, handled);
                if !finishing {
                    assert_eq!(caption(window.0), tr("long-capture-record-capacity"));
                    assert!(!input.recording.running());
                    assert!(input.output.borrow().is_none());
                    command(window.0, 1);
                }
                drive(window.0, &input);
                pump(window.0, &input);
                assert_eq!(calls.load(Ordering::Acquire), 0);
                assert_eq!(
                    &*input.output.borrow().as_ref().unwrap().pixels,
                    first.bytes()
                );
            }
        }
    }
}

#[test]
fn bottom_then_three_left_pans_and_late_up_wheel_never_move_the_crop_up() {
    #[derive(Clone, Copy, Debug)]
    enum Paint {
        ThirdSample,
        DuringPan,
        Timeout,
    }
    struct Page {
        paint: Paint,
        wheels: Arc<AtomicUsize>,
        pans: Arc<AtomicUsize>,
        x: i32,
        y: i32,
        scroll: i32,
        pending: (i32, i32),
        returning: bool,
        observed: usize,
    }
    impl Page {
        fn pixels(&self, dx: i32, dy: i32) -> Frame {
            frame((self.x + dx) as u32, (self.y + self.scroll + dy) as u32)
        }
    }
    impl CaptureSource for Page {
        fn can_move(&self) -> bool {
            true
        }
        fn navigate(
            &mut self,
            axis: Axis,
            forward: bool,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            self.wheels.fetch_add(1, Ordering::AcqRel);
            match (axis, forward) {
                (Axis::Vertical, true) => self.scroll = 8,
                (Axis::Horizontal, false) => {}
                (Axis::Vertical, false) => {
                    self.returning = true;
                    if matches!(self.paint, Paint::Timeout) {
                        return Err(long_capture_source::scroll::DELIVERY_FAILED.into());
                    }
                }
                _ => panic!("unexpected direction"),
            }
            Ok(self.pixels(0, 0))
        }
        fn capture(
            &mut self,
            mode: CaptureMode,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            assert_eq!(mode, CaptureMode::Current);
            if self.returning {
                self.observed += 1;
                if self.observed >= 2 && !matches!(self.paint, Paint::DuringPan) {
                    self.scroll = 0;
                }
            }
            Ok(self.pixels(0, 0))
        }
        fn prepare_move(
            &mut self,
            step: (i32, i32),
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            if self.returning {
                assert!(
                    matches!(self.paint, Paint::DuringPan),
                    "premature crop: {:?}",
                    self.paint
                );
                self.scroll = 0;
            }
            self.pending = step;
            Ok(self.pixels(step.0, step.1))
        }
        fn finish_move(&mut self, accepted: bool) {
            if accepted {
                self.x += self.pending.0;
                self.y += self.pending.1;
                self.pans.fetch_add(1, Ordering::AcqRel);
            }
        }
    }
    for paint in [Paint::ThirdSample, Paint::DuringPan, Paint::Timeout] {
        let mut input = manual_input();
        let r = Region {
            left: 64,
            top: 64,
            width: 32,
            height: 48,
        };
        let wheels = Arc::new(AtomicUsize::new(0));
        let pans = Arc::new(AtomicUsize::new(0));
        let page = Page {
            paint,
            wheels: wheels.clone(),
            pans: pans.clone(),
            x: r.left,
            y: r.top,
            scroll: 0,
            pending: (0, 0),
            returning: false,
            observed: 0,
        };
        input.movement = movement::State::new(r);
        input.recording = State::new(Some(long_capture_source::scroll::Target::synthetic_bounds(
            r,
        )))
        .with_panoramic(Default::default());
        input.recording.preview_due.set(false);
        *input.job.borrow_mut() = SessionJob::start_panoramic_for(
            page.pixels(0, 0),
            page,
            Default::default(),
            OutputTarget::Document,
        )
        .unwrap();
        unsafe {
            let window = hidden(&input);
            for id in [111, 111, 109, 109, 109] {
                command(window.0, id);
                pump(window.0, &input);
            }
            let bottom = Region {
                left: 46,
                top: 73,
                ..r
            };
            assert_eq!(input.movement.region(), bottom);
            assert_eq!(
                input.job.borrow().snapshot().spatial_position,
                Some((-18, 17))
            );
            command(window.0, 108);
            let deadline = Instant::now() + Duration::from_secs(5);
            while input.job.borrow().snapshot().spatial_position != Some((-18, 9)) {
                super::super::super::handle(window.0, WM_TIMER, WPARAM(TIMER), LPARAM(0));
                assert_eq!(input.movement.region(), bottom, "{paint:?}");
                assert!(
                    input.recording.running() && Instant::now() < deadline,
                    "{paint:?}"
                );
            }
            pump(window.0, &input);
            assert_eq!(input.movement.region(), bottom, "{paint:?}");
            assert_eq!(wheels.load(Ordering::Acquire), 6, "{paint:?}");
            assert_eq!(pans.load(Ordering::Acquire), 4, "{paint:?}");
            assert_eq!(input.job.borrow().snapshot().frame_count, 7);
            assert_eq!(
                input
                    .recording
                    .minimap
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .active_viewport,
                (-18, 9, 32, 48)
            );
        }
    }
}

#[test]
fn panoramic_wheel_timeout_discards_queued_steps_and_resumes_passive_capture() {
    check_wheel_recovery(true, None, false);
    check_wheel_recovery(true, Some(Axis::Horizontal), false);
}

#[test]
fn panoramic_delayed_scroll_uses_one_wheel_and_never_adds_a_physical_step() {
    check_wheel_recovery(false, None, false);
    for axis in [Axis::Horizontal, Axis::Vertical] {
        for torn in [false, true] {
            check_wheel_recovery(false, Some(axis), torn);
        }
    }
}

fn check_wheel_recovery(timeout: bool, turn_to: Option<Axis>, torn: bool) {
    struct DelayedWheel {
        calls: Arc<AtomicUsize>,
        timeout: bool,
        turn_to: Option<Axis>,
        torn: bool,
    }
    impl CaptureSource for DelayedWheel {
        fn capture(
            &mut self,
            mode: CaptureMode,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            assert_eq!(mode, CaptureMode::Current);
            Ok(frame(if self.turn_to.is_some() { 4 } else { 0 }, 4))
        }
        fn navigate(
            &mut self,
            axis: Axis,
            forward: bool,
            _: &AtomicBool,
        ) -> std::result::Result<Frame, String> {
            let n = self.calls.fetch_add(1, Ordering::AcqRel);
            assert!(forward);
            let previous = || match self.turn_to {
                Some(Axis::Horizontal) => frame(0, 4),
                Some(Axis::Vertical) => frame(4, 0),
                None => frame(0, 0),
            };
            if self.turn_to.is_some() && n == 0 {
                assert_ne!(Some(axis), self.turn_to);
                return Ok(previous());
            }
            assert_eq!(axis, self.turn_to.unwrap_or(Axis::Vertical));
            if !self.timeout {
                // The first repaint can still contain motion on the old axis.
                return Ok(if self.torn { frame(3, 7) } else { previous() });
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
            DelayedWheel {
                calls: calls.clone(),
                timeout,
                turn_to,
                torn,
            },
            prefs,
            OutputTarget::Document,
        )
        .unwrap();
        input.recording.enabled = true;
        input.recording.preview_due.set(false);
        let window = hidden(&input);
        let turn = turn_to.is_some();
        let id = if turn_to == Some(Axis::Horizontal) {
            110
        } else {
            111
        };
        if turn {
            command(window.0, if id == 110 { 111 } else { 110 });
        }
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
