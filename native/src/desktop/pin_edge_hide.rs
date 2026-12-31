//! Static pins share `detect_snap_edge` with Live pins. This controller animates the dock
//! pill and hover reveal and preserves expanded coordinates for session snapshots.
use super::{
    pin_edge_pill::{EdgePill, EVENT_CLICK, WM_EDGE_PILL_EVENT},
    State,
};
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
use windows::Win32::Foundation::{HWND, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindow, IsWindowVisible, KillTimer, SetForegroundWindow, SetTimer, ShowWindow,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_CANCELMODE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOVING, WM_NCDESTROY, WM_NCMOUSELEAVE, WM_TIMER,
};

const SLIDE_TIMER: usize = 0x4FA8;
const LEAVE_TIMER: usize = 0x4FA9;

thread_local! {
    static LIVE_EDGE_PREFS: std::cell::Cell<EdgeHidePrefs> =
        std::cell::Cell::new(EdgeHidePrefs::default());
}

pub(super) fn set_live_prefs(prefs: EdgeHidePrefs) {
    LIVE_EDGE_PREFS.with(|cell| cell.set(prefs));
}

pub(super) fn live_prefs() -> EdgeHidePrefs {
    LIVE_EDGE_PREFS.with(|cell| cell.get())
}

#[derive(Default)]
struct Inner {
    motion: Motion,
    pill: EdgePill,
    tracker: Option<DragTracker>,
}

#[derive(Default)]
pub(super) struct EdgeHideState {
    inner: RefCell<Inner>,
}

pub(super) fn docked(state: &State) -> bool {
    state.edge_hide.inner.borrow().motion.docked.is_some()
}

pub(super) fn animating(state: &State) -> bool {
    state.edge_hide.inner.borrow().motion.animating()
}

/// Logical expanded frame for session snapshots while tucked behind the dock pill.
pub(super) fn expanded_rect(state: &State) -> Option<PinRect> {
    state
        .edge_hide
        .inner
        .borrow()
        .motion
        .docked
        .map(|d| d.expanded)
}

fn eligible(state: &State) -> bool {
    if state.pin_locked.get()
        || state.group_locked.get()
        || state.group_hidden.get()
        || super::tray::is_hidden(state)
        || state.click.signals.enabled.get()
        || state.session_end.paused()
        || state.modals.blocked()
        || state.file_dialog.get()
        || state.capture_active.get()
        || state.exit_requested.get()
        || super::pin_settings::is_open(state)
        || super::pin_palette_dock::opened(state)
    {
        return false;
    }
    let canvas = state.canvas.borrow();
    canvas.pinned
        && !canvas.crop_mode
        && canvas.tool == crate::editor::Tool::Pan
        && canvas.editor.draft().is_none()
        && canvas.minified.is_none()
}

unsafe fn start_slide(hwnd: HWND, state: &State, to: PinRect, retracting: bool) {
    let Some(from) = window_pin_rect(hwnd) else {
        return;
    };
    super::pin_window::animation::stop(hwnd, state);
    let sliding =
        state
            .edge_hide
            .inner
            .borrow_mut()
            .motion
            .start(hwnd, SLIDE_TIMER, from, to, retracting);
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
        let inner = state.edge_hide.inner.borrow();
        inner.motion.docked.filter(Docked::collapsed)
    };
    let Some(d) = info else {
        return;
    };
    let panel = state.tool_panel.get();
    if !panel.0.is_null() && IsWindowVisible(panel).as_bool() {
        let _ = ShowWindow(panel, SW_HIDE);
    }
    let _ = ShowWindow(hwnd, SW_HIDE);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let pr = pill_rect(d.edge, d.expanded, d.work, dpi);
    let accent = super::group_menu::current_accent(state)
        .unwrap_or(otter_core::group_palette::DEFAULT_ACCENT_RGB);
    let result = state
        .edge_hide
        .inner
        .borrow_mut()
        .pill
        .show(hwnd, d.edge, pr, dpi, accent);
    if let Err(error) = result {
        eprintln!("native-edge-pill-show: {error}");
        clear(hwnd, state);
    }
}

unsafe fn cursor_inside_cluster(hwnd: HWND, state: &State, docked: Docked) -> bool {
    let Some(pt) = cursor_pos() else {
        return false;
    };
    let dpi = GetDpiForWindow(hwnd).max(96);
    if docked.in_corridor(pt, dpi) {
        return true;
    }
    let in_hwnd = |h: HWND| {
        if h.0.is_null() || !IsWindowVisible(h).as_bool() {
            return false;
        }
        let mut rc = RECT::default();
        GetWindowRect(h, &mut rc).is_ok()
            && pt.x >= rc.left - 10
            && pt.x <= rc.right + 10
            && pt.y >= rc.top - 10
            && pt.y <= rc.bottom + 10
    };
    in_hwnd(hwnd) || in_hwnd(state.tool_panel.get())
}

pub(super) unsafe fn clear(hwnd: HWND, state: &State) {
    let had = {
        let mut inner = state.edge_hide.inner.borrow_mut();
        inner.pill.destroy();
        inner.tracker = None;
        inner.motion.clear()
    };
    let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
    let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
    if let Some(expanded) = had {
        if IsWindow(Some(hwnd)).as_bool() {
            place_immediate(hwnd, expanded);
            if !IsWindowVisible(hwnd).as_bool()
                && !state.group_hidden.get()
                && !super::tray::is_hidden(state)
            {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
}

pub(super) unsafe fn sync_prefs(hwnd: HWND, state: &State, prefs: EdgeHidePrefs) {
    let should_clear = state
        .edge_hide
        .inner
        .borrow()
        .motion
        .docked
        .is_some_and(|d| !d.edge.allowed(prefs));
    if should_clear {
        clear(hwnd, state);
    }
}

pub(super) unsafe fn sync_accent(state: &State, accent_rgb: u32) {
    state
        .edge_hide
        .inner
        .borrow_mut()
        .pill
        .set_accent(accent_rgb);
}

unsafe fn reveal_from_pill(hwnd: HWND, state: &State, undock: bool) {
    if state.group_hidden.get() || super::tray::is_hidden(state) {
        return;
    }
    let target = {
        let mut inner = state.edge_hide.inner.borrow_mut();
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
        let _ = SetForegroundWindow(hwnd);
    } else {
        // Poll via LEAVE_TIMER instead of arming TME_LEAVE while the window starts offscreen
        // (an offscreen TME_LEAVE fires WM_MOUSELEAVE immediately and causes hover bounce).
        if SetTimer(Some(hwnd), LEAVE_TIMER, LEAVE_POLL_MS, None) == 0 {
            clear(hwnd, state);
            return;
        }
        start_slide(hwnd, state, target.1, false);
    }
}

pub(super) unsafe fn observe(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> Option<LRESULT> {
    match msg {
        WM_EDGE_PILL_EVENT => {
            reveal_from_pill(hwnd, state, wp.0 == EVENT_CLICK);
            Some(LRESULT(0))
        }
        WM_ENTERSIZEMOVE => {
            let tracker = begin_drag(window_pin_rect(hwnd), cursor_pos().map(|p| (p.x, p.y)));
            let mut inner = state.edge_hide.inner.borrow_mut();
            inner.tracker = Some(tracker);
            inner.motion.clear();
            inner.pill.hide();
            let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
            let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
            None
        }
        WM_MOVING => {
            if let Some(tracker) = state.edge_hide.inner.borrow_mut().tracker.as_mut() {
                if let Some(pt) = cursor_pos() {
                    tracker.push((pt.x, pt.y), Instant::now());
                }
            }
            None
        }
        WM_CANCELMODE => {
            state.edge_hide.inner.borrow_mut().tracker = None;
            None
        }
        WM_EXITSIZEMOVE => {
            let mut tracker = state.edge_hide.inner.borrow_mut().tracker.take()?;
            let rect = window_pin_rect(hwnd)?;
            if let Some(pt) = cursor_pos() {
                tracker.push((pt.x, pt.y), Instant::now());
            }
            let (moved, signal) = tracker.finish(rect);
            let prefs = state.interaction_extras.get().edge_hide;
            if !moved || !prefs.enabled || !eligible(state) {
                if moved {
                    state.edge_hide.inner.borrow_mut().motion.docked = None;
                }
                return None;
            }
            let monitors = outer_monitors();
            let dpi = GetDpiForWindow(hwnd).max(96);
            let long_capture = state
                .canvas
                .borrow()
                .capture_source()
                .is_some_and(|s| s.is_long_capture());
            let off = state.edge_hide.inner.borrow_mut().motion.snap(
                &monitors,
                rect,
                signal,
                prefs,
                dpi,
                long_capture,
            );
            if let Some(off) = off {
                start_slide(hwnd, state, off, true);
            }
            None
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            maybe_retract(hwnd, state);
            None
        }
        WM_TIMER if wp.0 == SLIDE_TIMER => {
            let step =
                state
                    .edge_hide
                    .inner
                    .borrow_mut()
                    .motion
                    .tick(hwnd, SLIDE_TIMER, Instant::now());
            if let Some((next, done_retract)) = step {
                place_immediate(hwnd, next);
                if done_retract {
                    finish_retract(hwnd, state);
                }
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == LEAVE_TIMER => {
            maybe_retract(hwnd, state);
            Some(LRESULT(0))
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            if msg == WM_DISPLAYCHANGE {
                state.edge_hide.inner.borrow_mut().tracker = None;
            }
            if docked(state) {
                clear(hwnd, state);
            }
            None
        }
        WM_DESTROY | WM_NCDESTROY => {
            let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
            let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
            let mut inner = state.edge_hide.inner.borrow_mut();
            inner.tracker = None;
            inner.pill.destroy();
            inner.motion.clear();
            None
        }
        _ => None,
    }
}

unsafe fn maybe_retract(hwnd: HWND, state: &State) {
    let retract = {
        let mut inner = state.edge_hide.inner.borrow_mut();
        if inner.tracker.is_some() {
            return;
        }
        if inner.motion.docked.is_none() && !inner.motion.animating() {
            let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
            return;
        }
        let Some(target) = inner.motion.retract(Instant::now(), |d| {
            cursor_inside_cluster(hwnd, state, d) || !eligible(state)
        }) else {
            return;
        };
        target
    };
    let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
    start_slide(hwnd, state, retract, true);
}

#[cfg(test)]
#[test]
fn tray_hide_restores_edge_pin_geometry_and_ignores_queued_pill_events() {
    use windows::core::w;
    unsafe {
        let _apt = super::Apartment::new().unwrap();
        let state = State::new(None, false).unwrap();
        let window = super::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WS_POPUP,
                -900,
                -900,
                80,
                60,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let hwnd = window.0;
        let off = window_pin_rect(hwnd).unwrap();
        let expanded = PinRect {
            x: 55,
            y: 66,
            ..off
        };
        // A group switch may interrupt either the retract or the click-to-undock animation.
        for retracting in [true, false] {
            place_immediate(hwnd, off);
            let mut inner = state.edge_hide.inner.borrow_mut();
            inner.motion.docked = retracting.then_some(Docked::new(
                otter_core::pin_edge_hide::Edge::Left,
                expanded,
                expanded,
            ));
            let (from, to) = if retracting {
                (expanded, off)
            } else {
                (off, expanded)
            };
            assert!(inner.motion.start(hwnd, SLIDE_TIMER, from, to, retracting));
            drop(inner);
            super::tray::hide_with(hwnd, &state, || Ok(())).unwrap();
            observe(hwnd, &state, WM_EDGE_PILL_EVENT, WPARAM(EVENT_CLICK));
            assert!(!docked(&state) && !animating(&state));
            assert!(!IsWindowVisible(hwnd).as_bool());
            assert_eq!(window_pin_rect(hwnd), Some(expanded));
            super::tray::restore_with(hwnd, &state, |_, _| {}, |_| {});
            assert!(!super::tray::is_hidden(&state));
        }
    }
}
