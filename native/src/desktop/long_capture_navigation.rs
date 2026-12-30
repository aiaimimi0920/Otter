//! Direct manipulation of the accepted viewport. Scroll the original target
//! first, then move the real capture box only after confirmed non-movement.
use super::*;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON,
};

const MAX_STEPS: usize = 5;
const STEP_TTL: Duration = Duration::from_millis(850);
const DRAG_TIMER: usize = 0x4f66;
#[derive(Clone, Copy)]
struct Step {
    id: usize,
    when: Instant,
}

#[derive(Clone, Copy)]
enum Probe {
    Wheel(usize),
    Observe(usize),
    Confirm(usize),
    Verify(usize),
    Pan(usize),
    Moving(usize),
}
impl Probe {
    fn id(self) -> usize {
        match self {
            Self::Wheel(id)
            | Self::Observe(id)
            | Self::Confirm(id)
            | Self::Verify(id)
            | Self::Pan(id)
            | Self::Moving(id) => id,
        }
    }
}
#[derive(Clone, Copy)]
struct Drag {
    owner: HWND,
    last: POINT,
    stride: i32,
    direction: Option<usize>,
    travel: i32,
}

#[derive(Default)]
pub struct State {
    pub zoom: zoom::State,
    pub viewport: Cell<Option<RECT>>,
    pub surface: RefCell<Option<crate::software_dib::Bitmap>>,
    panel: Cell<Option<RECT>>,
    drag: Cell<Option<Drag>>,
    steps: RefCell<VecDeque<Step>>,
    probe: Cell<Option<Probe>>,
    stalled: Cell<bool>,
}

impl State {
    pub(super) fn dragging(&self) -> bool {
        self.drag.get().is_some()
    }

    // Keep both HWNDs at the same screen rectangle across asynchronous replies,
    // button-up, axis changes and toolbar commands. Only display changes reset it.
    pub(super) unsafe fn pin(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        if self.panel.get().is_none() && GetWindowRect(hwnd, &mut rect).is_ok() {
            self.panel.set(Some(rect));
        }
    }

    pub(super) unsafe fn pinned_panel(&self, hwnd: HWND) -> Option<RECT> {
        // A preview can settle between button-down and BN_CLICKED.
        if self.panel.get().is_none() && IsChild(hwnd, GetCapture()).as_bool() {
            self.pin(hwnd);
        }
        self.panel.get()
    }

    pub fn reset_panel(&self) {
        self.zoom.reset();
        self.panel.set(None);
    }

    fn end_drag(&self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        // UI thread only. Retire the gesture before synchronous WM_CAPTURECHANGED.
        unsafe {
            let _ = KillTimer(Some(drag.owner), DRAG_TIMER);
            if GetCapture() == drag.owner {
                let _ = ReleaseCapture();
            }
        }
        true
    }

    pub fn clear(&self) {
        self.zoom.cancel();
        self.clear_navigation();
    }

    fn clear_navigation(&self) {
        self.steps.borrow_mut().clear();
        self.probe.set(None);
        self.end_drag();
    }

    fn push(&self, id: usize, count: usize) {
        let mut q = self.steps.borrow_mut();
        // A turn cancels any unissued fallback, including the one being verified.
        if self.probe.get().is_some_and(|p| p.id() != id) {
            self.probe.set(None);
        }
        if q.back().is_some_and(|s| s.id != id) {
            q.clear();
        }
        // Drag input is continuous: never let a fast flick build up a long
        // backlog of wheel + confirmation + pan cycles after button-up.
        let limit = if self.drag.get().is_some() {
            // Keep the most recent notches. During a slow preview both slots
            // may already be stale; dropping fresh input loses the final pan.
            while q.len() > 2usize.saturating_sub(count) {
                q.pop_front();
            }
            2
        } else {
            MAX_STEPS
        };
        let room = limit.saturating_sub(q.len());
        q.extend(std::iter::repeat_n(
            Step {
                id,
                when: Instant::now(),
            },
            count.min(room),
        ));
    }

    // A late repaint belongs to the same explicit turn, not the previously
    // locked passive axis. No second wheel is sent to collect this sample.
    pub fn observing_axis(&self) -> Option<Axis> {
        match self.probe.get() {
            Some(Probe::Observe(id) | Probe::Confirm(id) | Probe::Verify(id)) => {
                Some(direction(id).0)
            }
            _ => self.drag.get()?.direction.map(|id| direction(id).0),
        }
    }

    /// Return true when navigation owns recovery instead of the passive sampler.
    pub unsafe fn completed(&self, hwnd: HWND, input: &Input, reply: &Completion) -> bool {
        let added = matches!(
            reply,
            Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Added { .. }))
        );
        if !matches!(
            reply,
            Completion::CaptureFailed(_) | Completion::SpatialAppend(_)
        ) {
            return false;
        }
        let probe = self.probe.take();
        let can_continue = input.recording.can_navigate() && !input.finish.pending();
        if matches!(reply, Completion::CaptureFailed(error) if error.starts_with(long_capture_source::scroll::DELIVERY_FAILED))
        {
            // Timeout is not proof that input was lost. Revalidate by sampling,
            // discarding queued momentum but never replaying the failed wheel.
            if let Some(Probe::Wheel(id)) = probe {
                self.steps.borrow_mut().clear();
                if can_continue {
                    self.probe.set(Some(Probe::Verify(id)));
                    input.recording.verify_navigation();
                    self.stalled.set(true);
                    status(hwnd, tr("long-capture-nav-idle"));
                }
            }
            return true;
        }
        // Torn paints and rejected crop candidates both need a fresh sample
        // at the original position before any queued wheel can run. Verify
        // is observation-only: even an unchanged reply cannot authorize pan.
        if let Some(
            Probe::Wheel(id) | Probe::Observe(id) | Probe::Confirm(id) | Probe::Moving(id),
        ) = probe
        {
            if can_continue
                && matches!(
                    reply,
                    Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Rejected(_)))
                )
            {
                self.steps.borrow_mut().clear();
                self.probe.set(Some(Probe::Verify(id)));
                input.recording.verify_navigation();
                return true;
            }
        }
        if matches!(
            reply,
            Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Duplicate))
        ) {
            if can_continue {
                match probe {
                    Some(Probe::Wheel(id)) => {
                        self.probe.set(Some(Probe::Observe(id)));
                        input.recording.verify_navigation();
                    }
                    Some(Probe::Observe(id)) => {
                        // The first two reads can both predate the browser's
                        // first paint. Keep the same axis and wheel owner.
                        self.probe.set(Some(Probe::Confirm(id)));
                        input.recording.verify_navigation();
                    }
                    Some(Probe::Confirm(id)) => {
                        // Fallback belongs only to this step. The next wheel may
                        // land over a different scrollable part of the same root.
                        self.probe.set(Some(Probe::Pan(id)));
                    }
                    _ => {}
                }
            }
        } else if !added && probe.is_some() {
            // A discarded turn's late reply must not erase the new direction.
            self.steps.borrow_mut().clear();
        }
        if added && self.stalled.replace(false) && !input.finish.pending() {
            status(hwnd, tr("long-capture-recording"));
        }
        false
    }
}

fn direction(id: usize) -> (Axis, bool) {
    (
        if matches!(id, 109 | 110) {
            Axis::Horizontal
        } else {
            Axis::Vertical
        },
        id >= 110,
    )
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn drag_keeps_recent_notches_during_a_slow_preview() {
    let nav = State::default();
    nav.drag.set(Some(Drag {
        owner: HWND::default(),
        last: POINT::default(),
        stride: 12,
        direction: Some(111),
        travel: 0,
    }));
    let stale = Instant::now() - STEP_TTL - Duration::from_secs(1);
    nav.steps.borrow_mut().extend(
        [Step {
            id: 111,
            when: stale,
        }; 2],
    );
    nav.push(111, 1);
    let q = nav.steps.borrow();
    assert_eq!(q.len(), 2);
    assert_eq!(q[0].when, stale);
    assert!(q[1].when > stale);
    drop(q);
    nav.push(111, 20);
    assert_eq!(nav.steps.borrow().len(), 2);
    assert!(nav.steps.borrow().iter().all(|s| s.when > stale));
    nav.push(109, 1);
    assert_eq!(nav.steps.borrow().len(), 1);
    assert_eq!(nav.steps.borrow()[0].id, 109);
}

pub fn allowed(input: &Input, id: usize) -> bool {
    !input.recording.trim.active.get()
        && input.recording.can_navigate()
        && !input.finish.pending()
        && (108..=111).contains(&id)
}

pub unsafe fn click(hwnd: HWND, input: &Input, id: usize) {
    if allowed(input, id) && !crate::desktop::capture_input::finish_route::suspended(hwnd) {
        input.recording.nav.pin(hwnd);
        input.recording.nav.push(id, 1);
        if !input.job.borrow().is_pending() {
            recording::drive(hwnd, input);
        }
    }
}

pub unsafe fn drive(hwnd: HWND, input: &Input) {
    let nav = &input.recording.nav;
    if input.finish.pending() || crate::desktop::capture_input::finish_route::suspended(hwnd) {
        nav.clear();
        return;
    }
    if !input.recording.can_navigate() {
        nav.clear_navigation();
        return;
    }
    if input.job.borrow().is_pending() {
        return;
    }
    if let Some(probe) = nav.probe.get() {
        if let Probe::Pan(id) = probe {
            nav.probe.set(None);
            if let Err(key) = movement::pan(hwnd, input, id) {
                nav.steps.borrow_mut().clear();
                nav.stalled.set(true);
                status(hwnd, tr(key));
            } else {
                nav.probe.set(Some(Probe::Moving(id)));
            }
        }
        return;
    }
    loop {
        let Some(step) = nav.steps.borrow_mut().pop_front() else {
            return;
        };
        if step.when.elapsed() > STEP_TTL {
            continue;
        }
        let (axis, forward) = direction(step.id);
        let result = input.job.borrow_mut().navigate(axis, forward);
        if result.is_ok() {
            nav.probe.set(Some(Probe::Wheel(step.id)));
            waiting(hwnd, input);
        } else {
            nav.clear();
            status(hwnd, tr("long-capture-sample-failed"));
        }
        return;
    }
}

unsafe fn extend(hwnd: HWND, input: &Input, point: POINT) {
    let nav = &input.recording.nav;
    let Some(mut drag) = nav.drag.get() else {
        return;
    };
    let dx = point.x - drag.last.x;
    let dy = point.y - drag.last.y;
    // Accumulate small moves from one anchor before deciding a turn. A short
    // deliberate pull starts a step; subsequent notches keep their full stride.
    let threshold = (drag.stride * 5 / 12).max(1);
    if dx == 0 && dy == 0 {
        return;
    }
    // Measure intent from recent motion, not the leftover distance to an
    // old step. Prefer the current axis for roughly diagonal cursor jitter.
    let horizontal = if (dx.abs() - dy.abs()).abs() * 3 <= dx.abs().max(dy.abs()) {
        drag.direction.map_or(dx.abs() > dy.abs(), |id| {
            direction(id).0 == Axis::Horizontal
        })
    } else {
        dx.abs() > dy.abs()
    };
    let (id, delta) = if horizontal {
        (if dx > 0 { 110 } else { 109 }, dx)
    } else {
        (if dy > 0 { 111 } else { 108 }, dy)
    };
    if drag.direction != Some(id) {
        // Sideways hand jitter during an established drag must not cancel
        // a pending vertical step. A deliberate turn still uses one anchor.
        let turn = drag
            .direction
            .is_some_and(|old| direction(old).0 != direction(id).0);
        let required = if turn { drag.stride * 2 / 3 } else { threshold };
        if delta.abs() < required {
            return;
        }
        // Cancel even before the first notch on a new axis or reversal. A
        // previously delivered wheel can finish, but can no longer trigger pan.
        nav.steps.borrow_mut().clear();
        nav.probe.set(None);
        drag.direction = Some(id);
        drag.travel = drag.stride - threshold;
    }
    drag.last = point;
    drag.travel += delta.abs();
    let count = drag.travel / drag.stride;
    drag.travel %= drag.stride;
    nav.drag.set(Some(drag));
    if count == 0 {
        return;
    }
    nav.push(id, count as usize);
    if !input.job.borrow().is_pending() {
        recording::drive(hwnd, input);
    }
}

pub unsafe fn release(hwnd: HWND, input: &Input) {
    if input.recording.trim.end(false)
        || input.recording.nav.zoom.cancel()
        || input.recording.nav.end_drag()
    {
        refresh(hwnd);
    }
}

pub unsafe fn message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    input: &Input,
) -> Option<isize> {
    let nav = &input.recording.nav;
    let client = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if nav.zoom.message(hwnd, msg, wp, client, input) {
        return Some(1);
    }
    if trim::message(hwnd, msg, wp, client, input) {
        return Some(1);
    }
    let enabled = || {
        !input.recording.trim.active.get()
            && input.recording.can_navigate()
            && !input.finish.pending()
            && !crate::desktop::capture_input::finish_route::suspended(hwnd)
    };
    match msg {
        WM_PAINT if nav.surface.borrow().is_some() => {
            // The front HWND is clipped to the current viewport and buttons.
            // Mirror the same DIB as the click-through backing; no second render.
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let r = ps.rcPaint;
            if let Some(surface) = nav.surface.borrow().as_ref() {
                let _ = BitBlt(
                    dc,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    Some(surface.dc()),
                    r.left,
                    r.top,
                    SRCCOPY,
                );
            }
            let _ = EndPaint(hwnd, &ps);
        }
        WM_SETCURSOR if wp.0 == hwnd.0 as usize && enabled() => {
            let mut p = POINT::default();
            if GetCursorPos(&mut p).is_err()
                || !ScreenToClient(hwnd, &mut p).as_bool()
                || !trim::contains(nav.viewport.get()?, p)
            {
                return None;
            }
            if let Ok(cursor) = LoadCursorW(None, IDC_SIZEALL) {
                SetCursor(Some(cursor));
                SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1);
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if enabled() && GetCapture().is_invalid() => {
            let r = nav.viewport.get()?;
            if !trim::contains(r, client) {
                return None;
            }
            let mut anchor = client;
            if !ClientToScreen(hwnd, &mut anchor).as_bool() {
                return None;
            }
            SetCapture(hwnd);
            if GetCapture() == hwnd {
                let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
                nav.clear();
                nav.pin(hwnd);
                nav.drag.set(Some(Drag {
                    owner: hwnd,
                    last: anchor,
                    stride: px(12, dpi),
                    direction: None,
                    travel: 0,
                }));
                if SetTimer(Some(hwnd), DRAG_TIMER, 32, None) == 0 {
                    release(hwnd, input);
                } else {
                    refresh(hwnd);
                }
            }
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if nav.drag.get().is_some() => {
            let mut point = client;
            if enabled() && GetCapture() == hwnd && ClientToScreen(hwnd, &mut point).as_bool() {
                extend(hwnd, input, point);
            } else {
                release(hwnd, input);
                nav.clear();
                return Some(1);
            }
            if msg == WM_LBUTTONUP || wp.0 & 1 == 0 {
                release(hwnd, input);
            }
        }
        WM_TIMER if wp.0 == DRAG_TIMER && nav.dragging() => {
            // A non-activating HWND can miss button-up outside its visible area.
            let mut point = POINT::default();
            if enabled() && GetCapture() == hwnd && GetCursorPos(&mut point).is_ok() {
                let down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
                extend(hwnd, input, point);
                if !down {
                    release(hwnd, input);
                }
            } else {
                release(hwnd, input);
                nav.clear();
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED if nav.drag.get().is_some() => {
            release(hwnd, input);
            nav.clear();
        }
        _ => return None,
    }
    Some(1)
}
