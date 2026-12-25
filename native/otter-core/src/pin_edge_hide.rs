//! Pure geometry for 4-edge pin auto-hide: size-ratio-adaptive offscreen overflow or fast-drag
//! cursor edge collision detection, multi-monitor interior seam filtering, taskbar-aware bottom
//! docking, obsidian dock pill placement, and ease-out slide interpolation.
use crate::{pin_geometry::PinRect, wave2_prefs::EdgeHidePrefs};

#[path = "pin_edge_hide_gesture.rs"]
mod gesture;
pub use gesture::{DragSignal, DragTracker};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn allowed(self, prefs: EdgeHidePrefs) -> bool {
        prefs.enabled
            && match self {
                Self::Left => prefs.left,
                Self::Right => prefs.right,
                Self::Top => prefs.top,
                Self::Bottom => prefs.bottom,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorWork {
    pub monitor: PinRect,
    pub work: PinRect,
}

const EXPAND_GAP_DIP: i64 = 0;
const HOVER_MARGIN_DIP: i64 = 12;
const PILL_THICKNESS_DIP: i64 = 10;
const PILL_MIN_LEN_DIP: i64 = 64;
const PILL_MAX_LEN_DIP: i64 = 128;
const SEAM_TOLERANCE_PX: i64 = 4;
const MIN_OVERFLOW_BPS: i64 = 2_000; // 20% offscreen threshold for small/medium pins.
const MAX_OVERFLOW_BPS: i64 = 8_000; // 80% offscreen threshold for large/oversized pins.
const SMALL_RATIO_BPS: i64 = 3_500; // <= 35% of work-area axis stays at 20%.
const LARGE_RATIO_BPS: i64 = 7_500; // >= 75% of work-area axis reaches 80%.
const MAX_VISIBLE_BPS: i64 = 1_500; // 15% of the work-area width (left/right) or height (top/bottom).

/// Adaptive offscreen overflow threshold in basis points (`0..=10_000`) scaled by the pin's
/// axis-aligned share of the monitor work area (`pin_dim / work_dim`):
/// - `<= 35%` of screen: `20%` (`2000` bps)
/// - `35%..75%` of screen: linearly ramps `20% -> 80%`
/// - `>= 75%` of screen: `80%` (`8000` bps)
pub fn adaptive_overflow_bps(pin_dim: i64, work_dim: i64) -> i64 {
    if pin_dim <= 0 || work_dim <= 0 {
        return MIN_OVERFLOW_BPS;
    }
    let ratio_bps = (pin_dim.saturating_mul(10_000) / work_dim).clamp(0, LARGE_RATIO_BPS);
    if ratio_bps <= SMALL_RATIO_BPS {
        return MIN_OVERFLOW_BPS;
    }
    if ratio_bps >= LARGE_RATIO_BPS {
        return MAX_OVERFLOW_BPS;
    }
    MIN_OVERFLOW_BPS
        + (ratio_bps - SMALL_RATIO_BPS) * (MAX_OVERFLOW_BPS - MIN_OVERFLOW_BPS)
            / (LARGE_RATIO_BPS - SMALL_RATIO_BPS)
}

fn scale_dip(dip: i64, dpi: u32) -> i64 {
    let d = i64::from(dpi.max(48));
    (dip * d + 48) / 96
}

fn right_of(r: PinRect) -> i64 {
    i64::from(r.x) + i64::from(r.width)
}

fn bottom_of(r: PinRect) -> i64 {
    i64::from(r.y) + i64::from(r.height)
}

fn spans_overlap(a0: i64, a1: i64, b0: i64, b1: i64) -> bool {
    a0.max(b0) < a1.min(b1)
}

/// Find the monitor sharing the largest overlap with `pin`, falling back to the monitor
/// containing `cursor` when a fast-flung pin lies mostly outside all display rects.
pub fn owning_monitor_index(
    monitors: &[MonitorWork],
    pin: PinRect,
    cursor: Option<(i32, i32)>,
) -> Option<usize> {
    let (pl, pt, pr, pb) = (
        i64::from(pin.x),
        i64::from(pin.y),
        right_of(pin),
        bottom_of(pin),
    );
    let mut best: Option<(usize, i64)> = None;
    for (idx, m) in monitors.iter().enumerate() {
        let (ml, mt, mr, mb) = (
            i64::from(m.monitor.x),
            i64::from(m.monitor.y),
            right_of(m.monitor),
            bottom_of(m.monitor),
        );
        let ow = (pr.min(mr) - pl.max(ml)).max(0);
        let oh = (pb.min(mb) - pt.max(mt)).max(0);
        let area = ow.saturating_mul(oh);
        if area > 0 && best.is_none_or(|(_, ba)| area > ba) {
            best = Some((idx, area));
        }
    }
    if let Some((i, _)) = best {
        return Some(i);
    }
    if let Some((cx, cy)) = cursor {
        let (cx, cy) = (i64::from(cx), i64::from(cy));
        if let Some(i) = monitors.iter().position(|m| {
            cx >= i64::from(m.monitor.x)
                && cx < right_of(m.monitor)
                && cy >= i64::from(m.monitor.y)
                && cy < bottom_of(m.monitor)
        }) {
            return Some(i);
        }
    }
    None
}

/// Determine whether `[left, right, top, bottom]` of `monitors[index]` are outer screen edges
/// (not shared interior seams bordering another display along the pin's perpendicular span).
pub fn outer_edges(
    monitors: &[MonitorWork],
    index: usize,
    pin: PinRect,
    prefs: EdgeHidePrefs,
) -> [bool; 4] {
    let Some(cur) = monitors.get(index) else {
        return [false; 4];
    };
    let mut allowed = [prefs.left, prefs.right, prefs.top, prefs.bottom];
    if !prefs.seam_guard {
        return allowed;
    }
    let (cl, ct, cr, cb) = (
        i64::from(cur.monitor.x),
        i64::from(cur.monitor.y),
        right_of(cur.monitor),
        bottom_of(cur.monitor),
    );
    let (pl, pt, pr, pb) = (
        i64::from(pin.x),
        i64::from(pin.y),
        right_of(pin),
        bottom_of(pin),
    );
    for (i, other) in monitors.iter().enumerate() {
        if i == index {
            continue;
        }
        let (ol, ot, or_, ob) = (
            i64::from(other.monitor.x),
            i64::from(other.monitor.y),
            right_of(other.monitor),
            bottom_of(other.monitor),
        );
        if (or_ - cl).abs() <= SEAM_TOLERANCE_PX && spans_overlap(pt, pb, ot, ob) {
            allowed[0] = false;
        }
        if (ol - cr).abs() <= SEAM_TOLERANCE_PX && spans_overlap(pt, pb, ot, ob) {
            allowed[1] = false;
        }
        if (ob - ct).abs() <= SEAM_TOLERANCE_PX && spans_overlap(pl, pr, ol, or_) {
            allowed[2] = false;
        }
        if (ot - cb).abs() <= SEAM_TOLERANCE_PX && spans_overlap(pl, pr, ol, or_) {
            allowed[3] = false;
        }
    }
    allowed
}

/// Ordinary docking requires both adaptive overflow and at most 15% of the work-area
/// axis still covered by the pin. A fast contact during this drag bypasses both
/// checks only if the pin still crosses that same eligible edge on release.
pub fn detect_snap_edge(
    monitors: &[MonitorWork],
    pin: PinRect,
    signal: DragSignal,
    prefs: EdgeHidePrefs,
) -> Option<(Edge, PinRect)> {
    snap_edge(monitors, pin, signal, prefs, false)
}

/// Veto only the winning edge so a blocked slow drag at a corner cannot
/// fall through to a different edge.
pub fn detect_long_capture_edge(
    monitors: &[MonitorWork],
    pin: PinRect,
    signal: DragSignal,
    prefs: EdgeHidePrefs,
) -> Option<(Edge, PinRect)> {
    snap_edge(monitors, pin, signal, prefs, true)
}

fn snap_edge(
    monitors: &[MonitorWork],
    pin: PinRect,
    signal: DragSignal,
    prefs: EdgeHidePrefs,
    long_capture: bool,
) -> Option<(Edge, PinRect)> {
    if !prefs.enabled || pin.width == 0 || pin.height == 0 {
        return None;
    }
    let idx = owning_monitor_index(monitors, pin, signal.cursor)?;
    let mon = monitors[idx];
    let work = mon.work;
    let [allow_l, allow_r, allow_t, allow_b] = outer_edges(monitors, idx, pin, prefs);

    let (pl, pt, pr, pb) = (
        i64::from(pin.x),
        i64::from(pin.y),
        right_of(pin),
        bottom_of(pin),
    );
    let (wl, wt, wr, wb) = (
        i64::from(work.x),
        i64::from(work.y),
        right_of(work),
        bottom_of(work),
    );
    let (w, h) = (i64::from(pin.width), i64::from(pin.height));
    let (work_w, work_h) = ((wr - wl).max(1), (wb - wt).max(1));
    let vis_x = (pr.min(wr) - pl.max(wl)).max(0);
    let vis_y = (pb.min(wb) - pt.max(wt)).max(0);

    let candidates = [
        (allow_l, Edge::Left, (wl - pl).max(0), w, work_w, vis_x),
        (allow_r, Edge::Right, (pr - wr).max(0), w, work_w, vis_x),
        (allow_t, Edge::Top, (wt - pt).max(0), h, work_h, vis_y),
        (allow_b, Edge::Bottom, (pb - wb).max(0), h, work_h, vis_y),
    ];

    let mut best: Option<(Edge, i64)> = None;
    for (allowed, edge, overflow, dim, work_dim, visible_span) in candidates {
        if !allowed || overflow == 0 {
            continue;
        }
        let threshold_bps = adaptive_overflow_bps(dim, work_dim);
        let by_overflow = visible_span * 10_000 <= work_dim * MAX_VISIBLE_BPS
            && overflow.saturating_mul(10_000) >= dim.saturating_mul(threshold_bps);
        let by_collision = signal.contacted(mon, edge);
        if !by_overflow && !by_collision {
            continue;
        }
        // Rank deepest percentage overflow first; direct cursor edge collision breaks ties.
        let score = (overflow * 10_000 / dim.max(1)) * 2 + i64::from(by_collision);
        if best.is_none_or(|(_, bs)| score > bs) {
            best = Some((edge, score));
        }
    }
    let (edge, _) = best?;
    if long_capture && !signal.contacted(mon, edge) {
        // Measure the visible span perpendicular to the chosen edge on the
        // physical monitor, including any taskbar inset on that axis.
        let screen = mon.monitor;
        let (start, end, origin, extent) = match edge {
            Edge::Left | Edge::Right => (pl, pr, screen.x, screen.width),
            Edge::Top | Edge::Bottom => (pt, pb, screen.y, screen.height),
        };
        let (origin, extent) = (i64::from(origin), i64::from(extent));
        let visible = (end.min(origin + extent) - start.max(origin)).max(0);
        if visible * 10 >= extent {
            return None;
        }
    }
    Some((edge, work))
}

/// Completely offscreen slide endpoint immediately behind `work`'s docked edge.
pub fn offscreen_rect(edge: Edge, expanded: PinRect, work: PinRect) -> PinRect {
    let (wl, wt, wr, wb) = (
        i64::from(work.x),
        i64::from(work.y),
        right_of(work),
        bottom_of(work),
    );
    let (w, h) = (i64::from(expanded.width), i64::from(expanded.height));
    let clamp_y = i64::from(expanded.y).clamp(wt, (wb - h).max(wt));
    let clamp_x = i64::from(expanded.x).clamp(wl, (wr - w).max(wl));
    let (x, y) = match edge {
        Edge::Left => (wl - w, clamp_y),
        Edge::Right => (wr, clamp_y),
        Edge::Top => (clamp_x, wt - h),
        Edge::Bottom => (clamp_x, wb),
    };
    PinRect {
        x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width: expanded.width,
        height: expanded.height,
    }
}

/// Expanded hover-peek rectangle tucked flush against `work`'s docked `edge`.
pub fn peek_rect(edge: Edge, expanded: PinRect, work: PinRect, dpi: u32) -> PinRect {
    let gap = if EXPAND_GAP_DIP > 0 {
        scale_dip(EXPAND_GAP_DIP, dpi).max(2)
    } else {
        0
    };
    let (wl, wt, wr, wb) = (
        i64::from(work.x),
        i64::from(work.y),
        right_of(work),
        bottom_of(work),
    );
    let (w, h) = (i64::from(expanded.width), i64::from(expanded.height));
    let clamp_y = i64::from(expanded.y).clamp(wt, (wb - h).max(wt));
    let clamp_x = i64::from(expanded.x).clamp(wl, (wr - w).max(wl));
    let (x, y) = match edge {
        Edge::Left => (wl + gap, clamp_y),
        Edge::Right => ((wr - w - gap).max(wl), clamp_y),
        Edge::Top => (clamp_x, wt + gap),
        Edge::Bottom => (clamp_x, (wb - h - gap).max(wt)),
    };
    PinRect {
        x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width: expanded.width,
        height: expanded.height,
    }
}

/// Obsidian dock pill bounds flush to `work`'s docked edge (sits above visible taskbar for Bottom,
/// or flush with monitor bottom when taskbar is hidden).
pub fn pill_rect(edge: Edge, expanded: PinRect, work: PinRect, dpi: u32) -> PinRect {
    let thick = scale_dip(PILL_THICKNESS_DIP, dpi).clamp(8, 22);
    let min_len = scale_dip(PILL_MIN_LEN_DIP, dpi);
    let max_len = scale_dip(PILL_MAX_LEN_DIP, dpi);
    let (wl, wt, wr, wb) = (
        i64::from(work.x),
        i64::from(work.y),
        right_of(work),
        bottom_of(work),
    );
    let (w, h) = (i64::from(expanded.width), i64::from(expanded.height));
    // Center on the visible span, not an offscreen midpoint. Clamp the
    // entire DPI-scaled pill even when the work area is shorter than min_len.
    let position = |start: i32, size: i64, low: i64, high: i64| {
        let len = ((size * 48) / 100)
            .clamp(min_len, max_len)
            .min((high - low).max(1));
        let a = i64::from(start).max(low);
        let b = (i64::from(start) + size).min(high);
        let center = a + (b - a) / 2;
        ((center - len / 2).clamp(low, (high - len).max(low)), len)
    };
    let (x, y, pw, ph) = match edge {
        Edge::Left | Edge::Right => {
            let (py, len) = position(expanded.y, h, wt, wb);
            let thick = thick.min(wr - wl);
            let px = if edge == Edge::Left { wl } else { wr - thick };
            (px, py, thick, len)
        }
        Edge::Top | Edge::Bottom => {
            let (px, len) = position(expanded.x, w, wl, wr);
            let thick = thick.min(wb - wt);
            let py = if edge == Edge::Top { wt } else { wb - thick };
            (px, py, len, thick)
        }
    };
    PinRect {
        x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width: pw.max(4) as u32,
        height: ph.max(4) as u32,
    }
}

/// Connected hover corridor spanning the docked screen edge, pill strip, and expanded pin
/// with hysteresis padding so hovering the pill/edge never triggers false mouse-leave bounce.
pub fn hover_corridor(edge: Edge, expanded: PinRect, work: PinRect, dpi: u32) -> PinRect {
    let pad = scale_dip(HOVER_MARGIN_DIP, dpi).max(10);
    let pill = pill_rect(edge, expanded, work, dpi);
    let l = i64::from(expanded.x).min(i64::from(pill.x)) - pad;
    let t = i64::from(expanded.y).min(i64::from(pill.y)) - pad;
    let r = right_of(expanded).max(right_of(pill)) + pad;
    let b = bottom_of(expanded).max(bottom_of(pill)) + pad;
    PinRect {
        x: l.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y: t.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width: (r - l).clamp(1, i64::from(u32::MAX)) as u32,
        height: (b - t).clamp(1, i64::from(u32::MAX)) as u32,
    }
}

pub fn point_in_rect(r: PinRect, x: i32, y: i32) -> bool {
    let (x, y) = (i64::from(x), i64::from(y));
    x >= i64::from(r.x) && x < right_of(r) && y >= i64::from(r.y) && y < bottom_of(r)
}

/// Ease-out cubic position interpolation between `from` and `to` (`t` in `0.0..=1.0`).
pub fn interpolate(from: PinRect, to: PinRect, t: f32) -> PinRect {
    let u = 1.0 - t.clamp(0.0, 1.0);
    let ease = 1.0 - u * u * u;
    let lerp = |a: i32, b: i32| -> i32 {
        (f64::from(a) + (f64::from(b) - f64::from(a)) * f64::from(ease)).round() as i32
    };
    PinRect {
        x: lerp(from.x, to.x),
        y: lerp(from.y, to.y),
        width: to.width,
        height: to.height,
    }
}

#[cfg(test)]
#[path = "pin_edge_hide_tests.rs"]
mod tests;
