//! Deterministic work counters at the snapshot callback, not GPU timings.
use super::*;
use crate::live_frames::Source;
use std::{cell::Cell, sync::Arc};

const REGION: Region = Region {
    left: 10,
    top: 20,
    width: 30,
    height: 40,
};
const SIZE: SizeInt32 = SizeInt32 {
    Width: 1920,
    Height: 1080,
};

fn rect(x: i32, y: i32, w: i32, h: i32) -> RectInt32 {
    RectInt32 {
        X: x,
        Y: y,
        Width: w,
        Height: h,
    }
}

fn outside_all(list: &[RectInt32]) -> bool {
    read_rects(REGION, SIZE, Some(list.len() as u32), |dest| {
        dest.copy_from_slice(list);
        Some(dest.len() as u32)
    })
}

#[test]
fn only_complete_nonempty_disjoint_local_rectangles_allow_coalescing() {
    assert!(outside_all(&[
        rect(0, 0, 10, 70),
        rect(40, 0, 10, 70),
        rect(0, 0, 50, 20),
        rect(0, 60, 50, 10)
    ]));
    for (name, area) in [
        ("one pixel at top left", rect(0, 0, 11, 21)),
        ("one pixel at bottom right", rect(39, 59, 1, 1)),
        ("entire monitor", rect(0, 0, 1920, 1080)),
        ("negative", rect(-1, 0, 1, 1)),
        ("past surface", rect(1919, 0, 2, 1)),
        ("overflow", rect(1, i32::MAX, 1, 1)),
        ("empty", rect(1, 1, 1, 0)),
        ("inverted", rect(1, 1, -1, 1)),
    ] {
        assert!(!outside_all(&[rect(0, 1, 2, 3), area]), "{name}");
    }
    for count in [None, Some(0), Some(MAX_RECTS as u32 + 1), Some(u32::MAX)] {
        assert!(!read_rects(REGION, SIZE, count, |_| panic!("bad count")));
    }
    for read in [None, Some(1), Some(3)] {
        assert!(!read_rects(REGION, SIZE, Some(2), |dest| {
            dest.fill(rect(0, 0, 1, 1));
            read
        }));
    }
}

#[test]
fn first_frame_rebuild_callback_loss_and_untrusted_clocks_copy_immediately() {
    for mode in [None, Some(Mode::ReportAndRender), Some(Mode(99))] {
        assert!(Policy::for_mode(REGION, mode).is_none());
    }
    for (name, single, arrivals, stamp) in [
        ("two slots", false, 2, Some(11)),
        ("coalesced callbacks", true, 3, Some(11)),
        ("stale wake", true, 1, Some(11)),
        ("no time", true, 2, None),
        ("duplicate", true, 2, Some(10)),
        ("backwards", true, 2, Some(9)),
        ("long pause", true, 2, Some(11 + MAX_GAP_100NS)),
    ] {
        let mut policy = Policy::for_mode(REGION, Some(Mode::ReportOnly)).unwrap();
        assert!(!policy.defer(true, 1, Some(10), |_| panic!("first frame")));
        assert!(
            !policy.defer(single, arrivals, stamp, |_| panic!("{name}")),
            "{name}"
        );
    }
}

// Model 120 single arrivals at ~60 Hz. Drive the same two-slot collector, copy
// admission and frame source as the owner. Time only advances to a wake or tail.
fn copies(mode: Option<Mode>, inside: impl Fn(u32) -> bool) -> Vec<u32> {
    let mut policy = Policy::for_mode(REGION, mode);
    let source = Source::new();
    let mut consumer = source.subscribe().unwrap();
    let start = Instant::now();
    let now = Cell::new(start);
    let ready = Cell::new(None);
    let mut copies = Vec::new();
    let mut next = 1u32;
    while next <= 120 {
        let selected = collect(
            || now.get(),
            |deadline| {
                let at = start + Duration::from_micros(16_667) * next;
                if let Some(until) = deadline.filter(|d| next > 120 || *d < at) {
                    now.set(until);
                } else {
                    assert!(next <= 120);
                    now.set(at);
                    ready.set(Some(next));
                    next += 1;
                }
                Ok(())
            },
            || Ok(ready.take()),
            |&frame, single| {
                Ok(policy.as_mut().is_some_and(|p| {
                    p.defer(
                        single,
                        frame.into(),
                        Some(i64::from(frame) * 166_670),
                        |_| outside_all(&[rect(if inside(frame) { 10 } else { 40 }, 20, 1, 1)]),
                    )
                }))
            },
        )
        .unwrap();
        let (tile, stamp) = super::super::region_frame::snapshot(
            None,
            || panic!("unstamped fixture"),
            &mut || true,
            || {
                copies.push(selected);
                Ok(selected)
            },
        )
        .unwrap();
        assert!(stamp.is_none());
        assert_eq!(source.publish(tile).unwrap(), copies.len() as u64);
        assert_eq!(
            consumer.try_next().unwrap().unwrap().frame.resource,
            selected
        );
    }
    copies
}

#[test]
fn outside_activity_reduces_copy_entries_but_keeps_real_tail_and_active_frames() {
    let all: Vec<_> = (1..=120).collect();
    assert_eq!(copies(None, |_| false), all);
    assert_eq!(copies(Some(Mode::ReportOnly), |_| true), all);
    let quiet = copies(Some(Mode::ReportOnly), |_| false);
    assert_eq!(quiet, (1..=120).step_by(6).chain([120]).collect::<Vec<_>>());
    let bursts = copies(Some(Mode::ReportOnly), |n| matches!(n, 3..=8 | 119));
    assert_eq!(&bursts[..7], &[1, 3, 4, 5, 6, 7, 8]);
    assert!(bursts.ends_with(&[119, 120]));
}

#[test]
fn held_guard_returns_before_second_probe_and_newest_slot_must_copy() {
    let held = Arc::new(1);
    let old = Arc::downgrade(&held);
    let mut slots = [Some(held), None, Some(Arc::new(2)), Some(Arc::new(3))].into_iter();
    let mut reads = 0;
    let selected = collect(
        Instant::now,
        |_| Ok(()),
        || {
            reads += 1;
            if reads == 4 {
                assert!(old.upgrade().is_none());
            }
            Ok(slots.next().unwrap())
        },
        |_, single| Ok(single),
    )
    .unwrap();
    assert_eq!(*selected, 3);
    assert_eq!(reads, 4);
}

#[test]
fn idle_tail_wait_respects_cancellation_closure_and_consumer_retirement() {
    use super::super::signal::Signal;
    for case in ["stop", "closed", "retired"] {
        let (signal, receiver) = Signal::new();
        let frames = Source::<u8>::new();
        let mut consumer = Some(frames.subscribe().unwrap());
        let idle = signal.clone();
        frames.on_idle(Arc::new(move || idle.stop())).unwrap();
        let guard = Arc::new(7);
        let old = Arc::downgrade(&guard);
        let mut frame = Some(guard);
        signal.frame();
        signal.frame();
        assert_eq!(signal.arrivals(), 2);
        let result = collect(
            Instant::now,
            |deadline| {
                let Some(until) = deadline else {
                    return signal.wait(&receiver);
                };
                assert!(old.upgrade().is_some());
                match case {
                    "stop" => signal.stop(),
                    "closed" => signal.source_closed(),
                    _ => drop(consumer.take()),
                }
                signal.wait_until(&receiver, until)
            },
            || Ok(frame.take()),
            |_, _| Ok(true),
        );
        if case == "closed" {
            assert!(matches!(result, Err(Error::SourceClosed)));
        } else {
            assert!(matches!(result, Err(Error::Cancelled)), "{case}");
        }
        assert!(old.upgrade().is_none(), "{case}");
    }
}
