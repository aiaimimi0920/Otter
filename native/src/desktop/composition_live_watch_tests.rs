//! Synthetic frames and hidden or private-desktop HWNDs. No real capture or input.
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
    let menu = menu::streamlined_items(window.hwnd, &window.state);
    let watch = menu.iter().position(|i| i.children.is_some()).unwrap();
    assert_eq!(menu[watch + 1].command, menu::TOPMOST_CMD);
    assert!(menu[watch + 1].checked && menu[watch + 2].separator);
    let items = menu.iter().find_map(|i| i.children.as_ref()).unwrap();
    assert!(items.iter().any(|i| i.command == CENTRE && i.checked));
    assert!(items.iter().any(|i| i.command == CHANGE && i.checked));
    runner.poll(Some(&window));
    let cancel = c.cancel.borrow().clone().unwrap();
    assert_eq!(c.last.get().unwrap().0, 1);
    let flags = || window.state.chrome_flags(window.hwnd);
    assert!(flags().alert.is_none());
    window.start_pulse(Instant::now());
    assert!(matches!(flags().alert, Some((Trigger::Change, 1..=1000))));
    command(OFF);
    assert!(cancel.load(Ordering::Acquire));
    assert!(flags().alert.is_none());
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
    assert!(flags().alert.is_none());
}

#[test]
fn live_watch_flags_project_feed_centre_and_dpi_without_new_frames() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let source = Source::new();
    let consumer = source.subscribe().unwrap();
    let tap = consumer.observe();
    let window = LiveWindow::new(consumer, 128, 128).unwrap();
    window.watch_source(tap);
    let hwnd = window.hwnd;
    let flags = || window.state.chrome_flags(hwnd);
    let command = |cmd| unsafe {
        SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(cmd)), None);
    };
    let c = &window.state.watch;
    assert_eq!(flags().armed, None);
    assert_eq!(flags().dpi, unsafe {
        windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96)
    });
    for (cmd, rule) in [
        (CHANGE, Trigger::Change),
        (RED, Trigger::Red),
        (GREEN, Trigger::Green),
    ] {
        command(cmd);
        assert_eq!(flags().armed, Some((Some(rule), WatchFeed::Active, false)));
        command(CENTRE);
        command(cmd);
        assert_eq!(flags().armed, Some((Some(rule), WatchFeed::Active, true)));
        window.start_pulse(Instant::now());
        assert!(
            c.halo.take().is_none(),
            "hidden host must not create a popup"
        );
        assert!(matches!(flags().alert, Some((r, 1..=1000)) if r == rule));
        window.watch_held(true);
        assert_eq!(flags().armed, Some((Some(rule), WatchFeed::Held, true)));
        assert_eq!(flags().alert, None);
        window.watch_held(false);
        assert_eq!(flags().armed, Some((Some(rule), WatchFeed::Active, true)));
        c.fail(hwnd);
        assert_eq!(flags().armed, Some((None, WatchFeed::Failed, true)));
        assert_eq!(flags().alert, None);
        command(OFF);
        assert_eq!(flags().armed, None);
        command(CENTRE);
    }
}

#[test]
fn live_watch_pulse_decays_without_accelerating_or_restarting_sampling() {
    let c = Control::default();
    let hwnd = HWND::default();
    let start = Instant::now();
    c.trigger.set(Some(Trigger::Red));
    c.last.set(Some((1, start)));
    c.pulse.set(Some(start));
    for (ms, remaining) in [(0, 1000), (33, 991), (100, 975), (2000, 500), (3999, 1)] {
        let now = start + Duration::from_millis(ms);
        c.tick(hwnd, PULSE_TIMER, now);
        assert_eq!(c.alert(now), Some((Trigger::Red, remaining)));
        assert!(!c.due.get());
    }
    assert_eq!(c.alert(start + PULSE), None);
    c.tick(hwnd, PULSE_TIMER, start + PULSE);
    assert_eq!(c.pulse.get(), None);
    assert!(!c.due.get());
    c.tick(hwnd, TIMER, start + Duration::from_millis(749));
    assert!(!c.due.get());
    c.tick(hwnd, TIMER, start + INTERVAL);
    assert!(c.due.get());
    c.stop(hwnd);
    c.due.set(false);
    c.tick(hwnd, TIMER, start + PULSE);
    c.tick(hwnd, PULSE_TIMER, start + PULSE);
    assert!(!c.due.get());
}

#[test]
fn live_watch_halo_expands_contracts_and_fades_without_covering_the_pin() {
    use crate::desktop::composition::live::chrome::breathing_metrics;
    for dpi in [96, 144, 192] {
        let scale = dpi as f32 / 96.;
        let start = breathing_metrics(1000, dpi);
        let peak = breathing_metrics(857, dpi);
        let trough = breathing_metrics(714, dpi);
        let end = breathing_metrics(0, dpi);
        assert_eq!(start.pad_px, (18. * scale) as usize);
        assert_eq!(peak.pad_px, start.pad_px);
        assert_eq!(start.spread_px, 4. * scale);
        assert!((peak.spread_px - 15. * scale).abs() < 0.01);
        assert!((peak.rim_px - 3.5 * scale).abs() < 0.01);
        assert!((trough.spread_px - start.spread_px).abs() < 0.01);
        assert_eq!((end.strength, end.spread_px, end.rim_px), (0., 0., 0.));
        let p = peak.pad_px;
        let (w, h) = (64 + p * 2, 48 + p * 2);
        let stride = w + 9;
        let size = (w as u32, h as u32);
        for (rule, bgr) in [
            (Trigger::Change, [11u8, 158, 245]),
            (Trigger::Red, [94, 63, 244]),
            (Trigger::Green, [129, 185, 16]),
        ] {
            let mut pixels = vec![[255; 4]; stride * h];
            for (index, phase) in [&peak, &trough, &end].into_iter().enumerate() {
                halo::rasterize(&mut pixels, stride, size, rule, phase, index == 0);
                let at = |x: usize, y: usize| pixels[y * stride + x];
                for y in p..p + 48 {
                    for x in p..p + 64 {
                        assert_eq!(at(x, y), [0; 4], "{rule:?} ({x},{y})");
                    }
                }
                assert_eq!(at(0, p), [0; 4]);
                if index == 0 {
                    assert_eq!(at(0, 0), [0; 4], "{rule:?} {dpi} dpi outer corner");
                    assert!(at(p - 2, p - 2)[3] > 0, "{rule:?} {dpi} dpi near corner");
                }
                assert_eq!(at(p - (8. * scale) as usize, p)[3] > 0, index == 0);
                for (x, y) in [(p - 1, p), (p, p - 1), (p + 64, p), (p, p + 48)] {
                    let px = at(x, y);
                    assert_eq!(px[3] > 0, index != 2);
                    let expected =
                        bgr.map(|v| (f32::from(v) * f32::from(px[3]) / 255.).round() as u8);
                    assert_eq!(px[..3], expected, "{rule:?} {dpi} dpi");
                }
            }
        }
    }
}

#[test]
fn live_watch_halo_is_owned_click_through_and_follows_host_lifetime() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let source = Source::new();
        let consumer = source.subscribe().unwrap();
        let tap = consumer.observe();
        let window = LiveWindow::new(consumer, 128, 128).unwrap();
        window.watch_source(tap);
        let host = window.hwnd;
        let c = &window.state.watch;
        let popup = || {
            let value = c.halo.take();
            let handle = value.as_ref().map(|layer| layer.hwnd);
            c.halo.set(value);
            handle
        };
        let command = |cmd| {
            SendMessageW(host, WM_SYSCOMMAND, Some(WPARAM(cmd)), None);
        };
        command(RED);
        window.start_pulse(Instant::now());
        assert_eq!(popup(), None);
        window.show().unwrap();
        let hwnd = popup().expect("show restores the active halo");
        assert!(IsWindowVisible(hwnd).as_bool());
        assert_eq!(GetWindow(hwnd, GW_OWNER).unwrap(), host);
        let style = |h| WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        assert!(style(hwnd)
            .contains(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE));
        assert!(style(host).contains(WS_EX_TOPMOST));
        assert!(style(hwnd).contains(WS_EX_TOPMOST));
        let mut affinity = 0;
        GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        assert_eq!(
            SendMessageW(hwnd, WM_NCHITTEST, None, None).0,
            HTTRANSPARENT as isize
        );
        assert_eq!(
            SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None).0,
            MA_NOACTIVATE as isize
        );
        for pinned in [false, true] {
            command(menu::TOPMOST_CMD);
            let current = popup().unwrap();
            assert!(IsWindowVisible(current).as_bool());
            assert_eq!(GetWindow(current, GW_OWNER).unwrap(), host);
            assert_eq!(style(host).contains(WS_EX_TOPMOST), pinned);
            assert_eq!(style(current).contains(WS_EX_TOPMOST), pinned);
        }
        SetWindowPos(host, None, 80, 90, 180, 160, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
        let moved = popup().unwrap();
        assert!(style(moved).contains(WS_EX_TOPMOST));
        let mut rect = RECT::default();
        GetWindowRect(moved, &mut rect).unwrap();
        let pad = (18 * window.state.chrome_flags(host).dpi as i32 + 48) / 96;
        assert_eq!(
            rect,
            RECT {
                left: 80 - pad,
                top: 90 - pad,
                right: 260 + pad,
                bottom: 250 + pad
            }
        );
        window.pin_editing(true);
        assert!(!IsWindow(Some(moved)).as_bool());
        assert_eq!(popup(), None);
        window.pin_editing(false);
        let shown = popup().unwrap();
        let mut workspace = crate::workspace::Workspace::with_initial(window.unit_id().clone());
        let id = crate::workspace_id::UnitId::parse("halo-group").unwrap();
        for hidden in [true, false] {
            workspace
                .upsert_group(crate::workspace::Group {
                    id: id.clone(),
                    name: "盯屏".into(),
                    hidden,
                    locked: false,
                })
                .unwrap();
            if hidden {
                workspace
                    .assign_group(&[window.unit_id().clone()], Some(&id))
                    .unwrap();
            }
            window.sync_groups(&workspace, false).unwrap();
            assert_eq!(popup().is_none(), hidden);
        }
        assert!(!IsWindow(Some(shown)).as_bool());
        let restored = popup().unwrap();
        command(OFF);
        assert_eq!(popup(), None);
        assert!(!IsWindow(Some(restored)).as_bool());
        command(GREEN);
        window.start_pulse(Instant::now());
        let active = popup().unwrap();
        let _ = ShowWindow(host, SW_SHOWMINNOACTIVE);
        assert!(IsIconic(host).as_bool());
        assert_eq!(popup(), None);
        assert!(!IsWindow(Some(active)).as_bool());
        let _ = ShowWindow(host, SW_SHOWNOACTIVATE);
        let resumed = popup().unwrap();
        c.pulse.set(Some(Instant::now() - PULSE));
        SendMessageW(host, WM_TIMER, Some(WPARAM(PULSE_TIMER)), None);
        assert!(!IsWindow(Some(resumed)).as_bool());
        assert_eq!(popup(), None);
        assert_eq!(c.trigger.get(), Some(Trigger::Green));
        window.start_pulse(Instant::now());
        let final_hwnd = popup().unwrap();
        drop(window);
        assert!(!IsWindow(Some(final_hwnd)).as_bool());
    });
}
