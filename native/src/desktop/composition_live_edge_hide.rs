//! Live-pin 4-edge auto-hide adapter nested inside `composition_live_pin::Pin`, sharing the
//! obsidian + `#D9FF38` dock pill (`pin_edge_pill`) and drag velocity tracker with static pins.
use super::super::{input, State};
use crate::desktop::{
    pin_edge_hide::{begin_drag, outer_monitors},
    pin_edge_pill::{EdgePill, EVENT_CLICK, WM_EDGE_PILL_EVENT},
};
use otter_core::{
    pin_edge_hide::{
        detect_snap_edge, hover_corridor, interpolate, offscreen_rect, peek_rect, pill_rect,
        point_in_rect, DragTracker, Edge,
    },
    pin_geometry::PinRect,
    wave2_prefs::EdgeHidePrefs,
};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    UI::{Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

const SLIDE_TIMER: usize = 0x5750;
const LEAVE_TIMER: usize = 0x5751;
const SLIDE_TICK_MS: u32 = 16;
const LEAVE_POLL_MS: u32 = 120;
const SLIDE_DURATION: Duration = Duration::from_millis(130);
const REVEAL_GRACE: Duration = Duration::from_millis(320);

#[derive(Clone, Copy)]
struct Docked {
    edge: Edge,
    expanded: PinRect,
    work: PinRect,
    peeking: bool,
    revealed_at: Option<Instant>,
}

#[derive(Clone, Copy)]
struct SlideAnim {
    from: PinRect,
    to: PinRect,
    started: Instant,
    retracting: bool,
}

struct Inner {
    docked: Option<Docked>,
    anim: Option<SlideAnim>,
    pill: EdgePill,
    accent_rgb: u32,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            docked: None,
            anim: None,
            pill: EdgePill::default(),
            accent_rgb: otter_core::group_palette::DEFAULT_ACCENT_RGB,
        }
    }
}

#[derive(Default)]
pub(in super::super) struct LiveEdgeHide {
    inner: RefCell<Inner>,
    tracker: RefCell<Option<DragTracker>>,
}

impl LiveEdgeHide {
    pub(in super::super) fn take_drag(&self) -> Option<DragTracker> {
        self.tracker.take()
    }

    pub(in super::super) fn collapsed(&self) -> bool {
        self.inner.borrow().docked.is_some_and(|d| !d.peeking)
    }

    pub(in super::super) unsafe fn stop(&self, hwnd: HWND) {
        self.tracker.take();
        let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
        let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
        let mut inner = self.inner.borrow_mut();
        inner.pill.destroy();
        inner.anim = None;
        inner.docked = None;
    }

    pub(in super::super) unsafe fn hide_for_group(&self, hwnd: HWND) {
        self.tracker.take();
        let _ = ShowWindow(hwnd, SW_HIDE);
        self.clear(hwnd, false);
    }

    pub(in super::super) unsafe fn sync_accent(&self, accent_rgb: u32) {
        let mut inner = self.inner.borrow_mut();
        inner.accent_rgb = accent_rgb;
        inner.pill.set_accent(accent_rgb);
    }

    pub(in super::super) unsafe fn sync_prefs(&self, hwnd: HWND, prefs: EdgeHidePrefs) {
        let should_clear = self
            .inner
            .borrow()
            .docked
            .is_some_and(|d| !d.edge.allowed(prefs));
        if !should_clear {
            return;
        }
        self.clear(hwnd, true);
    }

    unsafe fn clear(&self, hwnd: HWND, reveal: bool) {
        let had = {
            let mut inner = self.inner.borrow_mut();
            inner.pill.destroy();
            let revealing = inner.anim.take().filter(|a| !a.retracting).map(|a| a.to);
            inner.docked.take().map(|d| d.expanded).or(revealing)
        };
        let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
        let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
        if let Some(expanded) = had {
            if IsWindow(Some(hwnd)).as_bool() {
                place_immediate(hwnd, expanded);
                if reveal && !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
    }
}

unsafe fn window_rect(hwnd: HWND) -> Option<PinRect> {
    let mut rc = RECT::default();
    GetWindowRect(hwnd, &mut rc).ok()?;
    Some(PinRect {
        x: rc.left,
        y: rc.top,
        width: (rc.right - rc.left).max(1) as u32,
        height: (rc.bottom - rc.top).max(1) as u32,
    })
}

unsafe fn cursor_pos() -> Option<POINT> {
    let mut pt = POINT::default();
    GetCursorPos(&mut pt).ok().map(|()| pt)
}

fn eligible(state: &State) -> bool {
    !state.closed.get()
        && !state.popup.get()
        && !state.menu_open.get()
        && !state.group_locked.get()
        && !state.group_hidden.get()
        && !state.pin.board.is_active()
}

unsafe fn start_slide(hwnd: HWND, state: &State, to: PinRect, retracting: bool) {
    let Some(from) = window_rect(hwnd) else {
        return;
    };
    if from.x == to.x && from.y == to.y {
        state.pin.edge_hide.inner.borrow_mut().anim = None;
        let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
        if retracting {
            finish_retract(hwnd, state);
        }
        return;
    }
    state.pin.edge_hide.inner.borrow_mut().anim = Some(SlideAnim {
        from,
        to,
        started: Instant::now(),
        retracting,
    });
    if SetTimer(Some(hwnd), SLIDE_TIMER, SLIDE_TICK_MS, None) == 0 {
        state.pin.edge_hide.inner.borrow_mut().anim = None;
        place_immediate(hwnd, to);
        if retracting {
            finish_retract(hwnd, state);
        }
    }
}

unsafe fn finish_retract(hwnd: HWND, state: &State) {
    let info = {
        let inner = state.pin.edge_hide.inner.borrow();
        inner.docked.filter(|d| !d.peeking)
    };
    let Some(d) = info else {
        return;
    };
    let _ = ShowWindow(hwnd, SW_HIDE);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let pr = pill_rect(d.edge, d.expanded, d.work, dpi);
    let mut inner = state.pin.edge_hide.inner.borrow_mut();
    let accent = inner.accent_rgb;
    let result = inner.pill.show(hwnd, d.edge, pr, dpi, accent);
    drop(inner);
    if let Err(error) = result {
        eprintln!("native-live-edge-pill-show: {error}");
        state.pin.edge_hide.clear(hwnd, !state.group_hidden.get());
    }
}

unsafe fn place_immediate(hwnd: HWND, rect: PinRect) {
    let _ = SetWindowPos(
        hwnd,
        None,
        rect.x,
        rect.y,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

pub(in super::super) unsafe fn on_drag_start(hwnd: HWND, state: &State, pointer: (i32, i32)) {
    let tracker = begin_drag(window_rect(hwnd), Some(pointer));
    state.pin.edge_hide.tracker.replace(Some(tracker));
    let mut inner = state.pin.edge_hide.inner.borrow_mut();
    inner.anim = None;
    inner.docked = None;
    inner.pill.hide();
    let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
    let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
}

pub(in super::super) fn on_drag_move(state: &State, pointer: (i32, i32)) {
    if let Some(tracker) = state.pin.edge_hide.tracker.borrow_mut().as_mut() {
        tracker.push(pointer, Instant::now());
    }
}

pub(in super::super) unsafe fn on_drag_end(
    hwnd: HWND,
    state: &State,
    tracker: DragTracker,
    moved: bool,
    resize: bool,
    prefs: EdgeHidePrefs,
) {
    let Some(rect) = window_rect(hwnd) else {
        return;
    };
    let (tracker_moved, signal) = tracker.finish(rect);
    if !moved || !tracker_moved || resize || !prefs.enabled || !eligible(state) {
        return;
    }
    let monitors = outer_monitors();
    let dpi = GetDpiForWindow(hwnd).max(96);
    if let Some((edge, work)) = detect_snap_edge(&monitors, rect, signal, prefs) {
        let expanded = peek_rect(edge, rect, work, dpi);
        let off = offscreen_rect(edge, expanded, work);
        state.pin.edge_hide.inner.borrow_mut().docked = Some(Docked {
            edge,
            expanded,
            work,
            peeking: false,
            revealed_at: None,
        });
        input::suspend(hwnd, state);
        start_slide(hwnd, state, off, true);
    } else {
        state.pin.edge_hide.inner.borrow_mut().docked = None;
    }
}

unsafe fn reveal_from_pill(hwnd: HWND, state: &State, undock: bool) {
    if state.group_hidden.get() || state.pin.edge_hide.tracker.borrow().is_some() {
        return;
    }
    let target = {
        let mut inner = state.pin.edge_hide.inner.borrow_mut();
        inner.pill.hide();
        let Some(d) = inner.docked.as_mut() else {
            return;
        };
        let off = offscreen_rect(d.edge, d.expanded, d.work);
        let expanded = d.expanded;
        if undock {
            inner.docked = None;
        } else {
            d.peeking = true;
            d.revealed_at = Some(Instant::now());
        }
        (off, expanded)
    };
    if !IsWindowVisible(hwnd).as_bool() {
        place_immediate(hwnd, target.0);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    if undock {
        let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
        start_slide(hwnd, state, target.1, false);
    } else {
        if SetTimer(Some(hwnd), LEAVE_TIMER, LEAVE_POLL_MS, None) == 0 {
            state.pin.edge_hide.clear(hwnd, true);
            return;
        }
        start_slide(hwnd, state, target.1, false);
    }
}

pub(super) unsafe fn handle(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> bool {
    match msg {
        WM_EDGE_PILL_EVENT => {
            reveal_from_pill(hwnd, state, wp.0 == EVENT_CLICK);
            true
        }
        WM_MOUSELEAVE => {
            maybe_retract(hwnd, state);
            false
        }
        WM_TIMER if wp.0 == SLIDE_TIMER => {
            let (next, done_retract) = {
                let mut inner = state.pin.edge_hide.inner.borrow_mut();
                let Some(anim) = inner.anim else {
                    let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
                    return true;
                };
                let t = (anim.started.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32())
                    .clamp(0.0, 1.0);
                let pos = interpolate(anim.from, anim.to, t);
                let finished = t >= 1.0;
                if finished {
                    inner.anim = None;
                    let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
                }
                (pos, finished && anim.retracting)
            };
            place_immediate(hwnd, next);
            if done_retract {
                finish_retract(hwnd, state);
            }
            true
        }
        WM_TIMER if wp.0 == LEAVE_TIMER => {
            maybe_retract(hwnd, state);
            true
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            if msg == WM_DISPLAYCHANGE {
                state.pin.edge_hide.take_drag();
            }
            state.pin.edge_hide.clear(hwnd, !state.group_hidden.get());
            false
        }
        _ => false,
    }
}

unsafe fn cursor_inside(hwnd: HWND, docked: Docked) -> bool {
    let Some(pt) = cursor_pos() else {
        return false;
    };
    let dpi = GetDpiForWindow(hwnd).max(96);
    if point_in_rect(
        hover_corridor(docked.edge, docked.expanded, docked.work, dpi),
        pt.x,
        pt.y,
    ) {
        return true;
    }
    let mut rc = RECT::default();
    GetWindowRect(hwnd, &mut rc).is_ok()
        && pt.x >= rc.left - 10
        && pt.x <= rc.right + 10
        && pt.y >= rc.top - 10
        && pt.y <= rc.bottom + 10
}

unsafe fn maybe_retract(hwnd: HWND, state: &State) {
    if state.pin.edge_hide.tracker.borrow().is_some() {
        return;
    }
    let retract = {
        let mut inner = state.pin.edge_hide.inner.borrow_mut();
        if inner.anim.is_some() {
            return;
        }
        let Some(d) = inner.docked.as_mut() else {
            let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
            return;
        };
        if !d.peeking
            || d.revealed_at.is_some_and(|t| t.elapsed() < REVEAL_GRACE)
            || cursor_inside(hwnd, *d)
            || !eligible(state)
        {
            return;
        }
        d.peeking = false;
        d.revealed_at = None;
        offscreen_rect(d.edge, d.expanded, d.work)
    };
    let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
    input::suspend(hwnd, state);
    start_slide(hwnd, state, retract, true);
}
