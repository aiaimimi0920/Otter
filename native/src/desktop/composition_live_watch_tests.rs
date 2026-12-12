//! Synthetic frames and a hidden local HWND. Never sample the desktop or send input.
use super::*;
use crate::{capture_color::SdrFrame, live_frames::Source};
use std::os::windows::io::AsRawHandle;
use windows::Win32::System::Threading::WaitForSingleObject;

const BLACK: [u8; 4] = [0, 0, 0, 255];
const SCARLET: [u8; 4] = [0, 0, 240, 255];
const LIME: [u8; 4] = [0, 210, 0, 255];
fn sample(colour: [u8; 4], points: usize) -> SdrFrame {
    let mut bytes = BLACK.repeat(100);
    for pixel in bytes.chunks_exact_mut(4).take(points) {
        pixel.copy_from_slice(&colour);
    }
    SdrFrame {
        width: 10,
        height: 10,
        pixels: bytes.into(),
    }
}

#[test]
fn live_watch_discriminates_bgra_colours_change_threshold_and_repeated_alerts() {
    let now = Instant::now();
    for (rule, colour, minimum) in [
        (Trigger::Change, SCARLET, 8),
        (Trigger::Red, SCARLET, 3),
        (Trigger::Green, LIME, 3),
    ] {
        let mut detector = worker::Detector::default();
        let size = [800, 600];
        let mut visit = |rgb, n, secs| {
            detector.observe(rule, size, sample(rgb, n), now + Duration::from_secs(secs))
        };
        assert!(!visit(BLACK, 100, 0), "{rule:?}: initial baseline");
        assert!(!visit(colour, minimum - 1, 1), "{rule:?}: below threshold");
        assert!(!visit(BLACK, 100, 2), "{rule:?}: reset");
        assert!(visit(colour, minimum, 3), "{rule:?}: crossing");
        assert!(!visit(BLACK, 100, 4), "{rule:?}: cooldown");
        assert!(!visit(colour, 100, 5), "{rule:?}: repeated crossing");
        assert!(!visit(colour, 100, 15), "{rule:?}: held");
        assert!(
            !detector.observe(
                rule,
                [640, 480],
                sample(BLACK, 100),
                now + Duration::from_secs(16)
            ),
            "{rule:?}: resize"
        );
        assert!(
            detector.observe(
                rule,
                [640, 480],
                sample(colour, 100),
                now + Duration::from_secs(17)
            ),
            "{rule:?}: new baseline"
        );
    }
    let mut red = worker::Detector::default();
    for colour in [
        BLACK,
        LIME,
        [240, 0, 0, 255],
        [0, 0, 255, 1],
        [190, 200, 210, 255],
    ] {
        assert!(!red.observe(Trigger::Red, [10, 10], sample(colour, 100), now));
    }
}

#[test]
fn live_watch_requires_local_owner_and_retires_reader_on_disable() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let source = Source::new();
    let consumer = source.subscribe().unwrap();
    let tap = consumer.observe();
    let window = LiveWindow::new(consumer, 128, 128).unwrap();
    let c = &window.state.watch;
    let command = |cmd| unsafe {
        SendMessageW(window.hwnd, WM_SYSCOMMAND, Some(WPARAM(cmd)), None);
    };
    let mut runner = Runner::default();
    command(RED);
    assert!(c.trigger.get().is_none());
    window.watch_source(tap);
    unsafe {
        super::super::tests::publish(&source);
    }
    runner.poll(Some(&window));
    assert!(runner.handle().is_none());
    command(CENTRE);
    command(CHANGE);
    let menu = menu::streamlined_items(&window.state);
    let items = menu.iter().find_map(|i| i.children.as_ref()).unwrap();
    assert!(items.iter().any(|i| i.command == CENTRE && i.checked));
    assert!(items.iter().any(|i| i.command == CHANGE && i.checked));
    runner.poll(Some(&window));
    let cancel = c.cancel.borrow().clone().unwrap();
    assert_eq!(c.last.get().unwrap().0, 1);
    assert!(c.notice().is_none());
    c.pulse.set(Some(Instant::now()));
    assert_eq!(c.notice(), Some("live-watch-changed"));
    command(OFF);
    assert!(cancel.load(Ordering::Acquire));
    assert!(c.notice().is_none());
    runner.poll(Some(&window));
    if let Some(handle) = runner.handle() {
        assert_eq!(
            unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 3000) },
            WAIT_OBJECT_0
        );
    }
    runner.poll(Some(&window));
    assert!(runner.handle().is_none());
    assert!(c.trigger.get().is_none());
    command(GREEN);
    window.watch_held(true);
    assert_eq!(c.status(None), "live-watch-held");
    runner.poll(Some(&window));
    assert!(runner.handle().is_none());
    window.watch_held(false);
    runner.poll(Some(&window));
    assert!(
        runner.handle().is_none(),
        "the retained frame cannot restart the sampler"
    );
    assert_eq!(
        c.status(Some(Instant::now() - Duration::from_secs(4))),
        "live-watch-retained"
    );
    window.block_local_input(true);
    runner.poll(Some(&window));
    command(RED);
    assert!(c.trigger.get().is_none());
    assert!(c.notice().is_none());
}
