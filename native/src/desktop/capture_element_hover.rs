//! Realtime selector adapter. Keep the cached EnumWindows hit on screen while
//! the geometry child warms up or times out. Only a stable, current hit can replace it.
use super::*;
use crate::{
    capture_hover_session::{Session, StartError, REFINEMENT_LIMIT},
    capture_uia_probe::Request,
    rect_hierarchy::{hit, Hierarchy, Rect},
};
use std::time::{Duration, Instant};
type Candidate = crate::desktop::capture_windows::Candidate;
const TIMER: usize = 0x3c21;
const REFINE_TICK_MS: u32 = 10;
const SLOT_RETRY_MS: u32 = 125;
const AIM_DWELL_DELAY: Duration = Duration::from_millis(55);
const ENTER_DWELL_DELAY: Duration = Duration::from_millis(100);
const SWEEP_DWELL_DELAY: Duration = Duration::from_millis(145);
const SETTLE_RADIUS_PX: i32 = 8;
const FAST_SWEEP_PX: i32 = 28;
const FAST_SWEEP_SPEED_PX_PER_SEC: f32 = 700.0;
const BORDER_WHOLE_MIN_W: i32 = 240;
const BORDER_WHOLE_MIN_H: i32 = 160;
const BORDER_WHOLE_MARGIN_PX: i32 = 6;

fn on_window_outer_border(root: Rect, x: i32, y: i32) -> bool {
    let (w, h) = (root[2] - root[0], root[3] - root[1]);
    if w < BORDER_WHOLE_MIN_W || h < BORDER_WHOLE_MIN_H {
        return false;
    }
    x - root[0] < BORDER_WHOLE_MARGIN_PX
        || root[2] - 1 - x < BORDER_WHOLE_MARGIN_PX
        || y - root[1] < BORDER_WHOLE_MARGIN_PX
        || root[3] - 1 - y < BORDER_WHOLE_MARGIN_PX
}

fn is_fast_sweep(prev: Option<(POINT, Instant)>, cur: POINT, now: Instant) -> bool {
    let Some((last, last_at)) = prev else {
        return false;
    };
    let step = (cur.x - last.x).abs().max((cur.y - last.y).abs());
    if step >= FAST_SWEEP_PX {
        return true;
    }
    let dt = now.duration_since(last_at).as_secs_f32();
    dt >= 0.004 && dt <= 0.25 && (step as f32 / dt) >= FAST_SWEEP_SPEED_PX_PER_SEC
}
type Start = fn() -> std::result::Result<Session, StartError>;
fn array(r: RECT) -> Rect {
    [r.left, r.top, r.right, r.bottom]
}
fn local(r: Rect, origin: POINT) -> Option<RECT> {
    Some(RECT {
        left: r[0].checked_sub(origin.x)?,
        top: r[1].checked_sub(origin.y)?,
        right: r[2].checked_sub(origin.x)?,
        bottom: r[3].checked_sub(origin.y)?,
    })
}
pub(super) struct Hover {
    candidates: Vec<Candidate>,
    session: std::result::Result<Session, StartError>,
    start: Start,
    point: Option<POINT>,
    request: Option<(Request, Rect)>,
    hierarchy: Option<Hierarchy>,
    owner: Option<usize>,
    since: Instant,
    dwell: Duration,
    submitted: Option<Instant>,
    dwell_anchor: Option<POINT>,
    last_point: Option<(POINT, Instant)>,
    wheel_pinned: bool,
}
impl Hover {
    pub fn new(candidates: Vec<Candidate>) -> Self {
        Self::with_start(candidates, Session::try_start)
    }
    fn with_start(candidates: Vec<Candidate>, start: Start) -> Self {
        Self {
            session: if candidates.is_empty() {
                Err(StartError::Unavailable)
            } else {
                start()
            },
            start,
            candidates,
            point: None,
            request: None,
            hierarchy: None,
            owner: None,
            since: Instant::now(),
            dwell: AIM_DWELL_DELAY,
            submitted: None,
            dwell_anchor: None,
            last_point: None,
            wheel_pinned: false,
        }
    }
    pub fn point(&self) -> Option<POINT> {
        self.point
    }
    pub fn recognizes(&self, point: POINT, origin: POINT, fallback: Option<RECT>) -> bool {
        let Some([x, y]) = point
            .x
            .checked_add(origin.x)
            .zip(point.y.checked_add(origin.y))
            .map(|(x, y)| [x, y])
        else {
            return false;
        };
        self.hierarchy
            .as_ref()
            .is_some_and(|tree| local(tree.root(), origin) == fallback && tree.recognizes([x, y]))
    }
    fn clear(&mut self) {
        if let Ok(s) = &mut self.session {
            s.invalidate()
        }
        self.request = None;
        self.point = None;
        self.hierarchy = None;
        self.owner = None;
        self.submitted = None;
        self.dwell = AIM_DWELL_DELAY;
        self.dwell_anchor = None;
        self.last_point = None;
        self.wheel_pinned = false;
    }
    fn interval(&self) -> u32 {
        self.interval_at(Instant::now())
    }
    fn interval_at(&self, now: Instant) -> u32 {
        if matches!(self.session, Err(StartError::Busy)) {
            SLOT_RETRY_MS
        } else if self.submitted.is_some() {
            REFINE_TICK_MS
        } else {
            let rem = self.dwell.saturating_sub(now.duration_since(self.since));
            (rem.as_millis() as u32).clamp(REFINE_TICK_MS, self.dwell.as_millis().max(1) as u32)
        }
    }
    fn update(&mut self, now: Instant) -> Option<Rect> {
        let (req, root) = self.request?;
        if matches!(self.session, Err(StartError::Busy)) {
            // A stable point needs no new mouse move to acquire the retired owner's slot.
            // Start the bounded warm-up window only when this selector actually owns it.
            self.session = (self.start)();
            match self.session {
                Ok(_) => self.since = now,
                Err(StartError::Busy) => return None,
                Err(StartError::Unavailable) => self.request = None,
            }
        }
        let s = self.session.as_mut().ok()?;
        if let Some(rects) = s.poll() {
            self.request = None;
            let next = Hierarchy::new(root, req.point, &rects);
            if self.hierarchy.as_ref().is_none_or(|old| {
                old.root() == root
                    && next
                        .as_ref()
                        .is_some_and(|tree| tree.refines(old.selected()))
            }) {
                self.hierarchy = next;
                self.owner = self.hierarchy.is_some().then_some(req.hwnd);
            }
            return self.hierarchy.as_ref().map(Hierarchy::selected);
        }
        if let Some(start) = self.submitted {
            if now.duration_since(start) >= REFINEMENT_LIMIT {
                self.request = None;
                s.invalidate()
            }
        } else if now.duration_since(self.since) > Duration::from_secs(2) {
            self.request = None;
        } else if now.duration_since(self.since) >= self.dwell && s.request(req, now) {
            self.submitted = Some(now);
        }
        None
    }
}
pub(super) unsafe fn stop(h: HWND, state: &Selection) {
    let _ = KillTimer(Some(h), TIMER);
    state.element.borrow_mut().clear();
}
pub(super) unsafe fn moved(h: HWND, state: &Selection, p: POINT) {
    let _ = KillTimer(Some(h), TIMER);
    let mut e = state.element.borrow_mut();
    let previous = e.hierarchy.take();
    let previous_owner = e.owner.take();
    let now = Instant::now();
    let prev_anchor = e.dwell_anchor;
    let prev_since = e.since;
    let prev_dwell = e.dwell;
    let prev_last = e.last_point;
    let prev_wheel_pinned = e.wheel_pinned;
    let prev_req_hwnd = e.request.map(|(r, _)| r.hwnd);
    e.clear();
    let (Some(x), Some(y)) = (
        p.x.checked_add(state.origin.x),
        p.y.checked_add(state.origin.y),
    ) else {
        return;
    };
    let fallback = state.hover.get();
    let candidate = e
        .candidates
        .iter()
        .find(|c| hit(array(c.0), [x, y]))
        .copied();
    let fast_sweep = is_fast_sweep(prev_last, p, now);
    e.point = Some(p);
    e.last_point = Some((p, now));
    let same_owner =
        previous_owner.is_none_or(|owner| candidate.is_some_and(|(_, hwnd, _)| hwnd == owner));
    if prev_wheel_pinned && !fast_sweep && same_owner {
        if let Some(t) = previous
            .filter(|t| fallback == local(t.root(), state.origin) && hit(t.selected(), [x, y]))
        {
            let selected = t.selected();
            e.hierarchy = Some(t);
            e.owner = previous_owner;
            e.wheel_pinned = true;
            state.hover.set(local(selected, state.origin));
            return;
        }
    } else if !fast_sweep {
        e.hierarchy = previous.and_then(|mut t| {
            (fallback == local(t.root(), state.origin) && same_owner && t.retain_at([x, y]))
                .then_some(t)
        });
        if let Some(selected) = e.hierarchy.as_ref().map(Hierarchy::selected) {
            e.owner = previous_owner;
            state.hover.set(local(selected, state.origin));
        }
    }
    if matches!(e.session, Err(StartError::Unavailable)) {
        return;
    }
    let Some((r, hwnd, pid)) = candidate else {
        return;
    };
    let Some(fallback) = fallback else {
        return;
    };
    let Some(local_root) = local(array(r), state.origin) else {
        return;
    };
    // Partially offscreen windows use the clipped selector root, not an
    // unbounded provider rectangle outside the actual selectable desktop.
    let mut clipped = RECT::default();
    if !windows::Win32::Graphics::Gdi::IntersectRect(&mut clipped, &local_root, &fallback).as_bool()
        || clipped != fallback
    {
        return;
    }
    let Ok(root) = crate::desktop::capture_crop::screen_rectangle(state.origin, fallback) else {
        return;
    };
    let root_arr = array(root);
    // Hovering a real window's outer border prioritizes instant whole-window capture.
    if on_window_outer_border(root_arr, x, y) {
        e.hierarchy = None;
        e.owner = Some(hwnd);
        state.hover.set(Some(fallback));
        return;
    }
    let within_settle = !fast_sweep
        && prev_req_hwnd == Some(hwnd)
        && prev_anchor
            .is_some_and(|a| (p.x - a.x).abs().max((p.y - a.y).abs()) <= SETTLE_RADIUS_PX);
    let desired_dwell = if fast_sweep {
        SWEEP_DWELL_DELAY
    } else if prev_req_hwnd != Some(hwnd) && previous_owner != Some(hwnd) {
        ENTER_DWELL_DELAY
    } else {
        AIM_DWELL_DELAY
    };
    e.point = Some(p);
    e.dwell_anchor = if within_settle { prev_anchor } else { Some(p) };
    e.since = if within_settle { prev_since } else { now };
    e.dwell = if within_settle {
        prev_dwell
    } else {
        desired_dwell
    };
    e.request = Some((
        Request {
            hwnd,
            pid,
            point: [x, y],
        },
        root_arr,
    ));
    SetTimer(Some(h), TIMER, e.interval(), None);
}
pub(super) unsafe fn dispatch(h: HWND, state: &Selection, msg: u32, wp: WPARAM) -> bool {
    let tick = msg == WM_TIMER && wp.0 == TIMER;
    if !tick && msg != WM_MOUSEWHEEL {
        return false;
    }
    if state.adjusting.get() || state.press.get().is_some() || state.model.get().rect.is_some() {
        if tick {
            stop(h, state)
        }
        return tick;
    }
    let mut e = state.element.borrow_mut();
    let rect = if tick {
        let interval = e.interval();
        let rect = e.update(Instant::now());
        if e.request.is_none() {
            let _ = KillTimer(Some(h), TIMER);
        } else if e.interval() != interval {
            SetTimer(Some(h), TIMER, e.interval(), None);
        }
        rect
    } else {
        let selected = e
            .hierarchy
            .as_mut()
            .map(|tree| tree.wheel((wp.0 >> 16) as i16));
        // A probe started by the preceding motion must not undo the user's
        // explicit wheel selection while the pointer remains inside that box.
        if selected.is_some() {
            e.wheel_pinned = true;
            if e.request.take().is_some() {
                if let Ok(session) = &mut e.session {
                    session.invalidate();
                }
                e.submitted = None;
                let _ = KillTimer(Some(h), TIMER);
            }
        }
        selected
    };
    drop(e);
    if let Some(r) = rect.and_then(|r| local(r, state.origin)) {
        let old = state.hover.replace(Some(r));
        if old != Some(r) {
            state.redraw_change(old, Some(r))
        }
        true
    } else {
        tick
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_element_provider_tests.rs"]
mod provider_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_element_hover_tests.rs"]
mod tests;
