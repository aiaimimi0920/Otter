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
    Pan(usize),
}
#[derive(Clone, Copy)]
struct Drag {
    panel: RECT,
    last: POINT,
    stride: i32,
    direction: Option<usize>,
    travel: i32,
}

#[derive(Default)]
pub struct State {
    pub viewport: Cell<Option<RECT>>,
    pub surface: RefCell<Option<crate::software_dib::Bitmap>>,
    drag: Cell<Option<Drag>>,
    steps: RefCell<VecDeque<Step>>,
    probe: Cell<Option<Probe>>,
    stalled: Cell<bool>,
}

impl State {
    pub(super) fn pinned_panel(&self) -> Option<RECT> {
        self.drag.get().map(|drag| drag.panel)
    }

    pub fn clear(&self) {
        self.steps.borrow_mut().clear();
        self.probe.set(None);
        self.drag.set(None);
    }

    fn push(&self, id: usize, count: usize) {
        let mut q = self.steps.borrow_mut();
        // A turn cancels any unissued fallback, including the one being verified.
        if matches!(self.probe.get(), Some(Probe::Wheel(old) | Probe::Observe(old) | Probe::Pan(old)) if old != id)
        {
            self.probe.set(None);
        }
        if q.back().is_some_and(|s| s.id != id) {
            q.clear();
        }
        // Drag input is continuous: never let a fast flick build up a long
        // backlog of wheel + confirmation + pan cycles after button-up.
        let limit = if self.drag.get().is_some() {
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
            Some(Probe::Observe(id)) => Some(direction(id).0),
            _ => None,
        }
    }

    /// Return true only for a failed delivery handled by this state machine.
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
                    self.probe.set(Some(Probe::Observe(id)));
                    input.recording.verify_navigation();
                    self.stalled.set(true);
                    status(hwnd, tr("long-capture-nav-idle"));
                }
            }
            return true;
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

pub fn allowed(input: &Input, id: usize) -> bool {
    input.recording.can_navigate() && !input.finish.pending() && (108..=111).contains(&id)
}

pub unsafe fn click(hwnd: HWND, input: &Input, id: usize) {
    if allowed(input, id) && !crate::desktop::capture_input::finish_route::suspended(hwnd) {
        input.recording.nav.push(id, 1);
        if !input.job.borrow().is_pending() {
            recording::drive(hwnd, input);
        }
    }
}

pub unsafe fn drive(hwnd: HWND, input: &Input) {
    let nav = &input.recording.nav;
    if !input.recording.can_navigate()
        || input.finish.pending()
        || crate::desktop::capture_input::finish_route::suspended(hwnd)
    {
        nav.clear();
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
    let threshold = (drag.stride / 4).max(1);
    if dx.abs().max(dy.abs()) < threshold {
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
        // Cancel even before the first notch on a new axis or reversal. A
        // previously delivered wheel can finish, but can no longer trigger pan.
        nav.steps.borrow_mut().clear();
        nav.probe.set(None);
        drag.direction = Some(id);
        drag.travel = drag.stride / 3;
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
    let dragging = input.recording.nav.drag.take().is_some();
    let _ = KillTimer(Some(hwnd), DRAG_TIMER);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if dragging {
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
    let enabled = || {
        input.recording.can_navigate()
            && !input.finish.pending()
            && !crate::desktop::capture_input::finish_route::suspended(hwnd)
    };
    match msg {
        WM_PAINT if nav.viewport.get().is_some() => {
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
            if let Ok(cursor) = LoadCursorW(None, IDC_SIZEALL) {
                SetCursor(Some(cursor));
                SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1);
            }
        }
        WM_LBUTTONDOWN if enabled() && GetCapture().is_invalid() => {
            let r = nav.viewport.get()?;
            if !(r.left..r.right).contains(&client.x) || !(r.top..r.bottom).contains(&client.y) {
                return None;
            }
            let mut anchor = client;
            let mut panel = RECT::default();
            if !ClientToScreen(hwnd, &mut anchor).as_bool()
                || GetWindowRect(hwnd, &mut panel).is_err()
            {
                return None;
            }
            SetCapture(hwnd);
            if GetCapture() == hwnd {
                let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
                nav.clear();
                nav.drag.set(Some(Drag {
                    panel,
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
            if enabled()
                && GetCapture() == hwnd
                && ClientToScreen(hwnd, &mut point).as_bool()
                && (wp.0 & 1 != 0 || msg == WM_LBUTTONUP)
            {
                extend(hwnd, input, point);
            } else {
                release(hwnd, input);
                nav.clear();
                return Some(1);
            }
            if msg == WM_LBUTTONUP {
                release(hwnd, input);
            }
        }
        WM_TIMER if wp.0 == DRAG_TIMER => {
            // A non-activating HWND can miss button-up outside its visible area.
            let mut point = POINT::default();
            if nav.drag.get().is_some()
                && enabled()
                && GetCapture() == hwnd
                && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
                && GetCursorPos(&mut point).is_ok()
            {
                extend(hwnd, input, point);
            } else {
                release(hwnd, input);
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
