//! Temporary cursor contacts for a single pin drag. Only velocity uses a rolling window;
//! contacts survive pauses and slow corrections until release or cancellation.
use super::{bottom_of, point_in_rect, right_of, Edge, MonitorWork, PinRect};
use std::time::{Duration, Instant};

const FAST_DRAG_PX_PER_SEC: f32 = 450.0;
const CURSOR_EDGE_TOL_PX: i64 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragSignal {
    pub(super) cursor: Option<(i32, i32)>,
    // Store geometry, not an enumeration index: the release snapshot may be reordered.
    contacts: [Option<MonitorWork>; 4],
}

impl DragSignal {
    pub(super) fn contacted(&self, monitor: MonitorWork, edge: Edge) -> bool {
        self.contacts[edge as usize] == Some(monitor)
    }

    fn record(&mut self, monitors: &[MonitorWork], (x, y): (i32, i32)) {
        let Some(&mon) = monitors.iter().find(|m| point_in_rect(m.monitor, x, y)) else {
            return;
        };
        let (x, y) = (i64::from(x), i64::from(y));
        // The work area is inside the monitor. Its edge band includes the taskbar.
        let work = mon.work;
        for (edge, hit) in [
            (Edge::Left, x <= i64::from(work.x) + CURSOR_EDGE_TOL_PX),
            (Edge::Right, x >= right_of(work) - 1 - CURSOR_EDGE_TOL_PX),
            (Edge::Top, y <= i64::from(work.y) + CURSOR_EDGE_TOL_PX),
            (Edge::Bottom, y >= bottom_of(work) - 1 - CURSOR_EDGE_TOL_PX),
        ] {
            if hit {
                self.contacts[edge as usize] = Some(mon);
            }
        }
    }
}

/// Created at drag start and consumed on release. Drop it to cancel the gesture.
pub struct DragTracker {
    start_rect: Option<PinRect>,
    monitors: Vec<MonitorWork>,
    samples: [Option<((i32, i32), Instant)>; 6],
    signal: DragSignal,
}

impl DragTracker {
    pub fn new(start_rect: Option<PinRect>, monitors: Vec<MonitorWork>) -> Self {
        Self {
            start_rect,
            monitors,
            samples: [None; 6],
            signal: DragSignal::default(),
        }
    }

    pub fn push(&mut self, cursor: (i32, i32), now: Instant) {
        self.samples.rotate_right(1);
        self.samples[0] = Some((cursor, now));
        self.signal.cursor = Some(cursor);
        let mut reference = None;
        for &(point, time) in self.samples[1..].iter().flatten() {
            let elapsed = now.duration_since(time);
            reference = Some((point, elapsed));
            if elapsed >= Duration::from_millis(60) {
                break;
            }
        }
        let Some(((x, y), elapsed)) = reference else {
            return;
        };
        let dt = elapsed.as_secs_f32();
        if dt <= 0.001 || dt > 0.35 {
            return;
        }
        let dx = i64::from(cursor.0) - i64::from(x);
        let dy = i64::from(cursor.1) - i64::from(y);
        if (dx as f32).hypot(dy as f32) / dt >= FAST_DRAG_PX_PER_SEC {
            self.signal.record(&self.monitors, cursor);
        }
    }

    pub fn finish(self, end_rect: PinRect) -> (bool, DragSignal) {
        let moved = self
            .start_rect
            .is_none_or(|s| s.x != end_rect.x || s.y != end_rect.y);
        (moved, self.signal)
    }
}
