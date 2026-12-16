//! Hidden recording dialog, real single-worker matching and synthetic current-frame
//! samples. No scrolling, external windows or clipboard access.
use super::*;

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
            if !cross_axis {
                // The fixture stays blank through every final retry. A missing
                // tail is not silently delivered as a successful full capture.
                assert_eq!(caption(window.0), tr("long-capture-confirm-partial"));
                assert!(input.output.borrow().is_none());
                assert!(!input.finish.pending());
                command(window.0, 1);
                pump(window.0, &input);
            }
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
fn persistent_change_needs_confirmation_and_never_promotes_unverified_bars() {
    unsafe {
        for confirmed in [true, false] {
            let (input, calls) = prepared(vec![changed()], confirmed);
            let window = hidden(&input);
            command(window.0, 1);
            pump(window.0, &input);
            let sampled = calls.load(Ordering::Acquire);
            assert!((1..=4).contains(&sampled));
            assert!(input.output.borrow().is_none());
            assert!(!input.finish.pending());
            assert_eq!(input.recording.schedule.borrow().phase(), Phase::Finished);
            assert_eq!(
                input.job.borrow().snapshot().frame_count,
                if confirmed { 3 } else { 2 }
            );
            assert_eq!(
                caption(window.0),
                tr(if confirmed {
                    "long-capture-confirm-partial"
                } else {
                    "long-capture-first-only"
                })
            );
            // Neither an arrow nor a raw capture command may mutate the result
            // covered by the partial-output prompt before it is accepted.
            command(window.0, 110);
            command(window.0, 101);
            assert!(!input.job.borrow().is_pending());
            command(window.0, 1);
            pump(window.0, &input);
            assert_eq!(calls.load(Ordering::Acquire), sampled);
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
            assert_eq!(caption(window.0), tr("long-capture-retrying"));
            super::super::super::handle(window.0, message, WPARAM(0), LPARAM(0));
            assert!(input.output.borrow().is_none());
            assert!(!input.recording.schedule.borrow().needs_timer(false));
            if message == WM_CLOSE {
                assert_eq!(input.recording.schedule.borrow().phase(), Phase::Cancelled);
            } else {
                assert!(!input.finish.pending());
                command(window.0, 1);
                pump(window.0, &input);
                // Stopping cancels resampling, not the gap that prompted it.
                assert!(input.output.borrow().is_none());
                assert!(!input.finish.pending());
                assert_eq!(caption(window.0), tr("long-capture-confirm-partial"));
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
