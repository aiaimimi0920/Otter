//! Live-pin 4-edge auto-hide adapter nested inside `composition_live_pin::Pin`, sharing the
//! obsidian + `#D9FF38` dock pill (`pin_edge_pill`) and drag velocity tracker with static pins.
use super::super::{input, State};
use crate::desktop::pin_edge_pill::{EdgePill, EVENT_CLICK, WM_EDGE_PILL_EVENT};
use otter_core::{
    pin_edge_hide::{pill_rect, DragTracker},
    pin_geometry::PinRect,
    wave2_prefs::EdgeHidePrefs,
};
use otter_media::pin_edge_window::{
    begin_drag, cursor_pos, outer_monitors, place_immediate, window_pin_rect, Docked, Motion,
    LEAVE_POLL_MS,
};
use std::{cell::RefCell, time::Instant};
use windows::Win32::Foundation::{HWND, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindow, IsWindowVisible, KillTimer, SetTimer, ShowWindow, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_TIMER,
};

const SLIDE_TIMER: usize = 0x5750;
const LEAVE_TIMER: usize = 0x5751;

struct Inner {
    motion: Motion,
    pill: EdgePill,
    accent_rgb: u32,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            motion: Motion::default(),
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
        self.inner
            .borrow()
            .motion
            .docked
            .is_some_and(|d| d.collapsed())
    }

    pub(in super::super) unsafe fn stop(&self, hwnd: HWND) {
        self.tracker.take();
        let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
        let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
        let mut inner = self.inner.borrow_mut();
        inner.pill.destroy();
        inner.motion.clear();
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
            .motion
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
            inner.motion.clear()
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

fn eligible(state: &State) -> bool {
    !state.closed.get()
        && !state.popup.get()
        && !state.menu_open.get()
        && !state.group_locked.get()
        && !state.group_hidden.get()
        && !state.pin.board.is_active()
}

unsafe fn start_slide(hwnd: HWND, state: &State, to: PinRect, retracting: bool) {
    let Some(from) = window_pin_rect(hwnd) else {
        return;
    };
    let sliding = state.pin.edge_hide.inner.borrow_mut().motion.start(
        hwnd,
        SLIDE_TIMER,
        from,
        to,
        retracting,
    );
    if !sliding {
        if from.x != to.x || from.y != to.y {
            place_immediate(hwnd, to);
        }
        if retracting {
            finish_retract(hwnd, state);
        }
    }
}

unsafe fn finish_retract(hwnd: HWND, state: &State) {
    let info = {
        let inner = state.pin.edge_hide.inner.borrow();
        inner.motion.docked.filter(Docked::collapsed)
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

pub(in super::super) unsafe fn on_drag_start(hwnd: HWND, state: &State, pointer: (i32, i32)) {
    let tracker = begin_drag(window_pin_rect(hwnd), Some(pointer));
    state.pin.edge_hide.tracker.replace(Some(tracker));
    let mut inner = state.pin.edge_hide.inner.borrow_mut();
    inner.motion.clear();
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
    let Some(rect) = window_pin_rect(hwnd) else {
        return;
    };
    let (tracker_moved, signal) = tracker.finish(rect);
    if !moved || !tracker_moved || resize || !prefs.enabled || !eligible(state) {
        return;
    }
    let monitors = outer_monitors();
    let dpi = GetDpiForWindow(hwnd).max(96);
    let off = state
        .pin
        .edge_hide
        .inner
        .borrow_mut()
        .motion
        .snap(&monitors, rect, signal, prefs, dpi, false);
    if let Some(off) = off {
        input::suspend(hwnd, state);
        start_slide(hwnd, state, off, true);
    }
}

unsafe fn reveal_from_pill(hwnd: HWND, state: &State, undock: bool) {
    if state.group_hidden.get() || state.pin.edge_hide.tracker.borrow().is_some() {
        return;
    }
    let target = {
        let mut inner = state.pin.edge_hide.inner.borrow_mut();
        inner.pill.hide();
        let Some(target) = inner.motion.reveal(undock, Instant::now()) else {
            return;
        };
        target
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
            let step = state.pin.edge_hide.inner.borrow_mut().motion.tick(
                hwnd,
                SLIDE_TIMER,
                Instant::now(),
            );
            if let Some((next, done_retract)) = step {
                place_immediate(hwnd, next);
                if done_retract {
                    finish_retract(hwnd, state);
                }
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
    if docked.in_corridor(pt, dpi) {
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
        if inner.motion.docked.is_none() && !inner.motion.animating() {
            let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
            return;
        }
        let Some(target) = inner.motion.retract(Instant::now(), |d| {
            cursor_inside(hwnd, d) || !eligible(state)
        }) else {
            return;
        };
        target
    };
    let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
    input::suspend(hwnd, state);
    start_slide(hwnd, state, retract, true);
}
