//! Static pins share `detect_snap_edge` with Live pins. This controller animates the dock
//! pill and hover reveal and preserves expanded coordinates for session snapshots.
use super::{
    pin_edge_pill::{EdgePill, EVENT_CLICK, WM_EDGE_PILL_EVENT},
    State,
};
#[path = "pin_edge_hide_drag.rs"]
mod drag;
pub(super) use drag::{begin_drag, outer_monitors};
use otter_core::{
    pin_edge_hide::{
        detect_long_capture_edge, detect_snap_edge, hover_corridor, interpolate, offscreen_rect,
        peek_rect, pill_rect, point_in_rect, DragTracker, Edge,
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

const SLIDE_TIMER: usize = 0x4FA8;
const LEAVE_TIMER: usize = 0x4FA9;
const SLIDE_TICK_MS: u32 = 16;
const LEAVE_POLL_MS: u32 = 120;
const SLIDE_DURATION: Duration = Duration::from_millis(130);
const REVEAL_GRACE: Duration = Duration::from_millis(320);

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

#[derive(Default)]
struct Inner {
    docked: Option<Docked>,
    anim: Option<SlideAnim>,
    pill: EdgePill,
    tracker: Option<DragTracker>,
}

#[derive(Default)]
pub(super) struct EdgeHideState {
    inner: RefCell<Inner>,
}

pub(super) fn docked(state: &State) -> bool {
    state.edge_hide.inner.borrow().docked.is_some()
}

pub(super) fn animating(state: &State) -> bool {
    state.edge_hide.inner.borrow().anim.is_some()
}

/// Logical expanded frame for session snapshots while tucked behind the dock pill.
pub(super) fn expanded_rect(state: &State) -> Option<PinRect> {
    state.edge_hide.inner.borrow().docked.map(|d| d.expanded)
}

unsafe fn window_pin_rect(hwnd: HWND) -> Option<PinRect> {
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
    if from.x == to.x && from.y == to.y {
        state.edge_hide.inner.borrow_mut().anim = None;
        let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
        if retracting {
            finish_retract(hwnd, state);
        }
        return;
    }
    state.edge_hide.inner.borrow_mut().anim = Some(SlideAnim {
        from,
        to,
        started: Instant::now(),
        retracting,
    });
    if SetTimer(Some(hwnd), SLIDE_TIMER, SLIDE_TICK_MS, None) == 0 {
        state.edge_hide.inner.borrow_mut().anim = None;
        place_immediate(hwnd, to);
        if retracting {
            finish_retract(hwnd, state);
        }
    }
}

unsafe fn finish_retract(hwnd: HWND, state: &State) {
    let info = {
        let inner = state.edge_hide.inner.borrow();
        inner.docked.filter(|d| !d.peeking)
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

unsafe fn cursor_inside_cluster(hwnd: HWND, state: &State, docked: Docked) -> bool {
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
        let revealing = inner.anim.as_ref().filter(|a| !a.retracting).map(|a| a.to);
        inner.anim = None;
        inner.tracker = None;
        inner.docked.take().map(|d| d.expanded).or(revealing)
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
            inner.docked = None;
            inner.anim = None;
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
                    state.edge_hide.inner.borrow_mut().docked = None;
                }
                return None;
            }
            let monitors = outer_monitors();
            let dpi = GetDpiForWindow(hwnd).max(96);
            let detect = if state
                .canvas
                .borrow()
                .capture_source()
                .is_some_and(|s| s.is_long_capture())
            {
                detect_long_capture_edge
            } else {
                detect_snap_edge
            };
            if let Some((edge, work)) = detect(&monitors, rect, signal, prefs) {
                let expanded = peek_rect(edge, rect, work, dpi);
                let off = offscreen_rect(edge, expanded, work);
                state.edge_hide.inner.borrow_mut().docked = Some(Docked {
                    edge,
                    expanded,
                    work,
                    peeking: false,
                    revealed_at: None,
                });
                start_slide(hwnd, state, off, true);
            } else {
                state.edge_hide.inner.borrow_mut().docked = None;
            }
            None
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            maybe_retract(hwnd, state);
            None
        }
        WM_TIMER if wp.0 == SLIDE_TIMER => {
            let (next, done_retract) = {
                let mut inner = state.edge_hide.inner.borrow_mut();
                let Some(anim) = inner.anim else {
                    let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
                    return Some(LRESULT(0));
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
            inner.anim = None;
            inner.docked = None;
            None
        }
        _ => None,
    }
}

unsafe fn maybe_retract(hwnd: HWND, state: &State) {
    let retract = {
        let mut inner = state.edge_hide.inner.borrow_mut();
        if inner.tracker.is_some() || inner.anim.is_some() {
            return;
        }
        let Some(d) = inner.docked.as_mut() else {
            let _ = KillTimer(Some(hwnd), LEAVE_TIMER);
            return;
        };
        if !d.peeking
            || d.revealed_at.is_some_and(|t| t.elapsed() < REVEAL_GRACE)
            || cursor_inside_cluster(hwnd, state, *d)
            || !eligible(state)
        {
            return;
        }
        d.peeking = false;
        d.revealed_at = None;
        offscreen_rect(d.edge, d.expanded, d.work)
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
            inner.docked = retracting.then_some(Docked {
                edge: Edge::Left,
                expanded,
                work: expanded,
                peeking: false,
                revealed_at: None,
            });
            inner.anim = Some(SlideAnim {
                from: off,
                to: if retracting { off } else { expanded },
                started: Instant::now(),
                retracting,
            });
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
