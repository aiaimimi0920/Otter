use super::*;
use std::time::{Duration, Instant};

#[test]
fn long_capture_snap_requires_strictly_less_than_a_tenth_except_fast_impact() {
    let main = mon(0, 0, 1920, 1080, 1040);
    let monitors = [main];
    let prefs = EdgeHidePrefs::default();
    for (edge, contact, tenth, above) in [
        (Edge::Left, (0, 400), 192, 240),
        (Edge::Right, (1919, 400), 192, 240),
        (Edge::Top, (600, 0), 108, 150),
        (Edge::Bottom, (600, 1079), 108, 180),
    ] {
        for visible in [tenth - 1, tenth, tenth + 1, above] {
            let pin = match edge {
                Edge::Left => rect(visible - 400, -1700, 400, 6000),
                Edge::Right => rect(1920 - visible, -1700, 400, 6000),
                Edge::Top => rect(500, visible - 5000, 400, 5000),
                Edge::Bottom => rect(500, 1080 - visible, 400, 5000),
            };
            let slow = sample(&monitors, contact, false);
            let snap = Some((edge, main.work));
            assert_eq!(detect_snap_edge(&monitors, pin, slow, prefs), snap);
            assert_eq!(
                detect_long_capture_edge(&monitors, pin, slow, prefs),
                snap.filter(|_| visible < tenth),
                "{edge:?} visible={visible}"
            );
            assert_eq!(
                detect_long_capture_edge(&monitors, pin, sample(&monitors, contact, true), prefs),
                snap
            );
        }
    }
    let mut left = mon(-1601, -200, 1601, 1000, 960);
    left.work.x += 40;
    left.work.width -= 40;
    let monitors = [main, left];
    let snap = |x, y| {
        detect_long_capture_edge(
            &monitors,
            rect(x, y, 400, 5000),
            DragSignal::default(),
            prefs,
        )
    };
    assert_eq!(snap(-1841, -300), Some((Edge::Left, left.work)));
    assert_eq!(
        snap(-1840, -300),
        None,
        "side taskbar must not reduce the monitor span"
    );
    assert_eq!(snap(500, 900), None);
    assert_eq!(snap(500, -4850), None);
}

#[test]
fn oversized_pill_centers_on_visible_span_and_fits_the_work_area() {
    for work in [
        mon(-1920, -300, 1920, 1080, 1040).work,
        mon(50, 20, 64, 58, 46).work,
    ] {
        for dpi in [96, 144, 240] {
            for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                let pin = rect(-2500, -2200, 9000, 12000);
                let expanded = peek_rect(edge, pin, work, dpi);
                let pill = pill_rect(edge, expanded, work, dpi);
                assert!(pill.x >= work.x && right_of(pill) <= right_of(work));
                assert!(pill.y >= work.y && bottom_of(pill) <= bottom_of(work));
                let center = |a: i32, size: u32| i64::from(a) + i64::from(size / 2);
                if matches!(edge, Edge::Left | Edge::Right) {
                    assert_eq!(center(pill.y, pill.height), center(work.y, work.height));
                } else {
                    assert_eq!(center(pill.x, pill.width), center(work.x, work.width));
                }
            }
        }
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> PinRect {
    PinRect {
        x,
        y,
        width,
        height,
    }
}

fn mon(x: i32, y: i32, w: u32, h: u32, work_h: u32) -> MonitorWork {
    MonitorWork {
        monitor: rect(x, y, w, h),
        work: rect(x, y, w, work_h),
    }
}

fn sample(monitors: &[MonitorWork], cursor: (i32, i32), fast: bool) -> DragSignal {
    let now = Instant::now();
    let mut drag = DragTracker::new(None, monitors.to_vec());
    if fast {
        drag.push((960, 520), now);
    }
    drag.push(cursor, now + Duration::from_millis(40));
    drag.finish(monitors[0].work).1
}

#[test]
fn twenty_percent_offscreen_and_fast_cursor_collision_trigger_docking() {
    let monitors = [mon(0, 0, 1920, 1080, 1040)];
    let prefs = EdgeHidePrefs::default();
    let slow = sample(&monitors, (100, 300), false);
    // Flush or 19% offscreen during slow drag must NOT trigger for a small pin.
    let flush_left = rect(0, 200, 300, 200);
    assert_eq!(detect_snap_edge(&monitors, flush_left, slow, prefs), None);
    let off_19 = rect(-57, 200, 300, 200);
    assert_eq!(detect_snap_edge(&monitors, off_19, slow, prefs), None);

    // Exactly 20% offscreen (60 / 300) triggers Left dock even on slow drag.
    let off_20 = PinRect {
        x: -60,
        y: 200,
        width: 300,
        height: 200,
    };
    assert_eq!(
        detect_snap_edge(&monitors, off_20, slow, prefs).map(|(e, _)| e),
        Some(Edge::Left)
    );

    // A fast impact still needs actual overflow when released, not just a flush pin.
    let near_right = PinRect {
        x: 1620,
        y: 200,
        width: 300,
        height: 200,
    };
    let fast_hit = sample(&monitors, (1919, 300), true);
    assert_eq!(
        detect_snap_edge(&monitors, near_right, fast_hit, prefs),
        None
    );
    let past_right = PinRect {
        x: 1621,
        ..near_right
    };
    assert_eq!(
        detect_snap_edge(&monitors, past_right, fast_hit, prefs),
        Some((Edge::Right, monitors[0].work))
    );
}

#[test]
fn visible_limit_is_per_axis_and_only_fast_cursor_contact_bypasses_it() {
    let monitors = [mon(0, 0, 1920, 1080, 1040)];
    let prefs = EdgeHidePrefs::default();
    let pin = |x, y| PinRect {
        x,
        y,
        width: 400,
        height: 300,
    };
    // Both positions meet the adaptive overflow threshold. The work-area caps are
    // 288px horizontally and 156px vertically, excluding the 40px taskbar.
    for (edge, at_limit, one_more, contact) in [
        (Edge::Left, pin(-112, 200), pin(-111, 200), (0, 300)),
        (Edge::Right, pin(1632, 200), pin(1631, 200), (1919, 300)),
        (Edge::Top, pin(500, -144), pin(500, -143), (600, 0)),
        (Edge::Bottom, pin(500, 884), pin(500, 883), (600, 1039)),
    ] {
        let snap = |rect, fast_drag, cursor| {
            let signal = sample(&monitors, cursor, fast_drag);
            detect_snap_edge(&monitors, rect, signal, prefs).map(|(e, _)| e)
        };
        assert_eq!(
            snap(at_limit, false, contact),
            Some(edge),
            "{edge:?} at 15%"
        );
        assert_eq!(
            snap(one_more, false, contact),
            None,
            "{edge:?} slow contact"
        );
        let inside = (contact.0.clamp(10, 1909), contact.1.clamp(10, 1029));
        assert_eq!(snap(one_more, true, inside), None, "{edge:?} speed only");
        assert_eq!(
            snap(one_more, true, contact),
            Some(edge),
            "{edge:?} fast contact"
        );
    }
}

#[test]
fn fast_contacts_survive_a_pause_and_slow_corrections_until_release() {
    let monitors = [mon(0, 0, 1920, 1080, 1040)];
    let now = Instant::now();
    let pin = |x, y| PinRect {
        x,
        y,
        width: 400,
        height: 300,
    };
    for (edge, hit, inward, crossed, flush, inside) in [
        (
            Edge::Left,
            (0, 300),
            (1, 0),
            pin(-1, 200),
            pin(0, 200),
            pin(1, 200),
        ),
        (
            Edge::Right,
            (1919, 300),
            (-1, 0),
            pin(1521, 200),
            pin(1520, 200),
            pin(1519, 200),
        ),
        (
            Edge::Top,
            (600, 0),
            (0, 1),
            pin(500, -1),
            pin(500, 0),
            pin(500, 1),
        ),
        (
            Edge::Bottom,
            (600, 1039),
            (0, -1),
            pin(500, 741),
            pin(500, 740),
            pin(500, 739),
        ),
    ] {
        let back = |n| (hit.0 + inward.0 * n, hit.1 + inward.1 * n);
        let mut drag = DragTracker::new(Some(pin(700, 400)), monitors.to_vec());
        drag.push(back(100), now);
        drag.push(hit, now + Duration::from_millis(40));
        // Wait two seconds, then overwrite every velocity sample away from the edge.
        for i in 0..=8 {
            drag.push(
                back(i * 10),
                now + Duration::from_millis(2040 + i as u64 * 100),
            );
        }
        let (moved, signal) = drag.finish(crossed);
        assert!(moved, "{edge:?}");
        let snap = |rect| detect_snap_edge(&monitors, rect, signal, EdgeHidePrefs::default());
        assert_eq!(
            snap(crossed),
            Some((edge, monitors[0].work)),
            "{edge:?} 1px"
        );
        assert_eq!(snap(flush), None, "{edge:?} flush");
        assert_eq!(snap(inside), None, "{edge:?} inside");
    }
}

#[test]
fn fast_contact_is_local_to_the_drag_monitor_and_eligible_edge() {
    let main = mon(0, 0, 1920, 1080, 1040);
    let left = mon(-1920, 0, 1920, 1080, 1040);
    let monitors = [left, main];
    let prefs = EdgeHidePrefs::default();
    let pin = PinRect {
        x: 1521,
        y: 200,
        width: 400,
        height: 300,
    };
    let impact = sample(&monitors, (1919, 300), true);
    assert_eq!(
        detect_snap_edge(&[main, left], pin, impact, prefs),
        Some((Edge::Right, main.work))
    );
    let above = PinRect {
        x: 500,
        y: -1,
        ..pin
    };
    assert_eq!(
        detect_snap_edge(&monitors, above, impact, prefs),
        None,
        "different edge"
    );
    let disabled = EdgeHidePrefs {
        right: false,
        ..prefs
    };
    assert_eq!(
        detect_snap_edge(&monitors, pin, impact, disabled),
        None,
        "disabled"
    );
    let across = PinRect { x: -399, ..pin };
    let unguarded = EdgeHidePrefs {
        seam_guard: false,
        ..prefs
    };
    assert_eq!(
        detect_snap_edge(&monitors, across, impact, unguarded),
        None,
        "other monitor"
    );
    let seam = sample(&monitors, (-1, 300), true);
    assert_eq!(
        detect_snap_edge(&monitors, across, seam, prefs),
        None,
        "guarded seam"
    );
    assert_eq!(
        detect_snap_edge(&monitors, across, seam, unguarded),
        Some((Edge::Right, left.work))
    );

    let now = Instant::now();
    let mut cancelled = DragTracker::new(None, monitors.to_vec());
    cancelled.push((1800, 300), now);
    cancelled.push((1919, 300), now + Duration::from_millis(40));
    drop(cancelled);
    let mut next = DragTracker::new(None, monitors.to_vec());
    next.push((1909, 300), now);
    next.push((1919, 300), now + Duration::from_millis(100));
    assert_eq!(
        detect_snap_edge(&monitors, pin, next.finish(pin).1, prefs),
        None,
        "new slow drag"
    );
}

#[test]
fn blocked_horizontal_overflow_does_not_mask_a_valid_vertical_snap() {
    let monitors = [mon(0, 0, 1920, 1080, 1040)];
    // Right has deeper overflow but 289px visible; Bottom has only 150px visible.
    let pin = PinRect {
        x: 1631,
        y: 890,
        width: 1500,
        height: 200,
    };
    for fast_drag in [false, true] {
        let signal = sample(&monitors, (1700, 1039), fast_drag);
        let snap = detect_snap_edge(&monitors, pin, signal, EdgeHidePrefs::default());
        assert_eq!(
            snap,
            Some((Edge::Bottom, monitors[0].work)),
            "fast={fast_drag}"
        );
    }
}

#[test]
fn large_and_oversized_pins_adapt_threshold_while_fast_edge_collision_still_docks() {
    let monitors = [mon(0, 0, 1920, 1080, 1040)];
    let prefs = EdgeHidePrefs::default();
    let slow = sample(&monitors, (900, 300), false);

    // Threshold curve checks: <=35% -> 20%, 50% -> 42.5%, 62.5% -> 61.25%, >=75% -> 80%.
    assert_eq!(adaptive_overflow_bps(300, 1920), 2_000);
    assert_eq!(adaptive_overflow_bps(672, 1920), 2_000);
    assert_eq!(adaptive_overflow_bps(960, 1920), 4_250);
    assert_eq!(adaptive_overflow_bps(1200, 1920), 6_125);
    assert_eq!(adaptive_overflow_bps(1440, 1920), 8_000);
    assert_eq!(adaptive_overflow_bps(2400, 1920), 8_000);

    // Large 1200px wide pin parked aside (55% = 660px offscreen) must NOT auto-hide on slow drag.
    let parked_large = PinRect {
        x: 1920 - 540,
        y: 120,
        width: 1200,
        height: 400,
    };
    assert_eq!(detect_snap_edge(&monitors, parked_large, slow, prefs), None);

    // Reaching the 61.25% overflow threshold alone still leaves too much visible.
    let pushed_large = PinRect {
        x: 1920 - 465,
        ..parked_large
    };
    assert_eq!(detect_snap_edge(&monitors, pushed_large, slow, prefs), None);
    let tucked_large = PinRect {
        x: 1920 - 288,
        ..parked_large
    };
    assert_eq!(
        detect_snap_edge(&monitors, tucked_large, slow, prefs).map(|(e, _)| e),
        Some(Edge::Right)
    );

    // A fast impact also works if the user releases exactly at the edge.
    let fast_right = sample(&monitors, (1919, 300), true);
    assert_eq!(
        detect_snap_edge(&monitors, parked_large, fast_right, prefs).map(|(e, _)| e),
        Some(Edge::Right)
    );

    // Even at 80% overflow, 300px still exceeds the 288px cap.
    let near_full_75 = PinRect {
        x: -1125,
        y: 120,
        width: 1500,
        height: 400,
    };
    assert_eq!(detect_snap_edge(&monitors, near_full_75, slow, prefs), None);
    let near_full_80 = PinRect {
        x: -1200,
        ..near_full_75
    };
    assert_eq!(detect_snap_edge(&monitors, near_full_80, slow, prefs), None);
    let tucked_full = PinRect {
        x: -1212,
        ..near_full_75
    };
    assert_eq!(
        detect_snap_edge(&monitors, tucked_full, slow, prefs).map(|(e, _)| e),
        Some(Edge::Left)
    );

    // An oversized capture must also respect the 15% cap, not its old 20% limit.
    let tall_full_screen = PinRect {
        x: 400,
        y: 0,
        width: 400,
        height: 3200,
    };
    for y in [0, 680, 832] {
        let tall = PinRect {
            y,
            ..tall_full_screen
        };
        assert_eq!(
            detect_snap_edge(&monitors, tall, slow, prefs),
            None,
            "y={y}"
        );
    }
    let tall_pushed_away = PinRect {
        y: 884,
        ..tall_full_screen
    };
    assert_eq!(
        detect_snap_edge(&monitors, tall_pushed_away, slow, prefs).map(|(e, _)| e),
        Some(Edge::Bottom)
    );
}

#[test]
fn bottom_edge_adapts_to_taskbar_and_dual_monitor_seam_guard() {
    let prefs = EdgeHidePrefs::default();
    // Taskbar visible (work_h = 1040 < monitor_h = 1080): pill sits flush above taskbar.
    let visible_tb = [mon(0, 0, 1920, 1080, 1040)];
    let bot_pin = PinRect {
        x: 500,
        y: 884,
        width: 300,
        height: 200,
    };
    let (edge, work) =
        detect_snap_edge(&visible_tb, bot_pin, DragSignal::default(), prefs).unwrap();
    assert_eq!(edge, Edge::Bottom);
    let pill = pill_rect(edge, bot_pin, work, 96);
    assert_eq!(pill.y + pill.height as i32, 1040);

    // Taskbar hidden (work_h == monitor_h == 1080): pill sits flush at bottom 1080.
    let hidden_tb = [mon(0, 0, 1920, 1080, 1080)];
    let bot_pin2 = PinRect {
        x: 500,
        y: 920,
        width: 300,
        height: 200,
    };
    let (edge2, work2) =
        detect_snap_edge(&hidden_tb, bot_pin2, DragSignal::default(), prefs).unwrap();
    assert_eq!(edge2, Edge::Bottom);
    let pill2 = pill_rect(edge2, bot_pin2, work2, 96);
    assert_eq!(pill2.y + pill2.height as i32, 1080);

    // Stacked monitors: bottom seam of upper monitor MUST NOT dock.
    let stacked = [mon(0, 0, 1920, 1080, 1080), mon(0, 1080, 1920, 1080, 1040)];
    assert_eq!(
        detect_snap_edge(&stacked, bot_pin2, DragSignal::default(), prefs),
        None
    );
}

#[test]
fn hover_corridor_covers_docked_edge_pill_and_expanded_pin_across_all_edges() {
    let work = PinRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let pin = PinRect {
        x: 400,
        y: 300,
        width: 320,
        height: 220,
    };
    for dpi in [96, 144, 192] {
        for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
            let expanded = peek_rect(edge, pin, work, dpi);
            let pill = pill_rect(edge, expanded, work, dpi);
            let corridor = hover_corridor(edge, expanded, work, dpi);
            let px = pill.x + (pill.width as i32) / 2;
            let py = pill.y + (pill.height as i32) / 2;
            assert!(point_in_rect(corridor, px, py), "{edge:?}@{dpi} pill");
            let edge_pt = match edge {
                Edge::Left => (work.x, py),
                Edge::Right => (work.x + work.width as i32 - 1, py),
                Edge::Top => (px, work.y),
                Edge::Bottom => (px, work.y + work.height as i32 - 1),
            };
            assert!(
                point_in_rect(corridor, edge_pt.0, edge_pt.1),
                "{edge:?}@{dpi} edge"
            );
            assert!(
                point_in_rect(
                    corridor,
                    expanded.x + (expanded.width as i32) / 2,
                    expanded.y + (expanded.height as i32) / 2
                ),
                "{edge:?}@{dpi} expanded"
            );
        }
    }
}
