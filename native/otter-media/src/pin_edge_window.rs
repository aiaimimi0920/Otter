//! Shared static/Live pin docking. Only the host owns HWNDs, pill visibility,
//! input suspension and eligibility. Return positions before any reentrant moves.
use otter_core::{
    pin_edge_hide::{
        detect_long_capture_edge, detect_snap_edge, hover_corridor, interpolate, offscreen_rect,
        peek_rect, point_in_rect, DragSignal, DragTracker, Edge, MonitorWork,
    },
    pin_geometry::PinRect,
    wave2_prefs::EdgeHidePrefs,
};
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const SLIDE_TICK_MS: u32 = 16;
pub const LEAVE_POLL_MS: u32 = 120;
const SLIDE_DURATION: Duration = Duration::from_millis(130);
const REVEAL_GRACE: Duration = Duration::from_millis(320);

#[derive(Clone, Copy)]
pub struct Docked {
    pub edge: Edge,
    pub expanded: PinRect,
    pub work: PinRect,
    // None means tucked away, including while sliding towards the pill.
    revealed_at: Option<Instant>,
}
impl Docked {
    pub fn new(edge: Edge, expanded: PinRect, work: PinRect) -> Self {
        Self {
            edge,
            expanded,
            work,
            revealed_at: None,
        }
    }
    pub fn collapsed(&self) -> bool {
        self.revealed_at.is_none()
    }
    pub fn offscreen(&self) -> PinRect {
        offscreen_rect(self.edge, self.expanded, self.work)
    }
    pub fn in_corridor(&self, pt: POINT, dpi: u32) -> bool {
        point_in_rect(
            hover_corridor(self.edge, self.expanded, self.work, dpi),
            pt.x,
            pt.y,
        )
    }
}
#[derive(Clone, Copy)]
struct SlideAnim {
    from: PinRect,
    to: PinRect,
    started: Instant,
    retracting: bool,
}
#[derive(Default)]
pub struct Motion {
    pub docked: Option<Docked>,
    anim: Option<SlideAnim>,
}
impl Motion {
    pub fn animating(&self) -> bool {
        self.anim.is_some()
    }
    pub fn clear(&mut self) -> Option<PinRect> {
        // Undocking clears the dock before the reveal slide finishes. A group
        // switch during that gap must still restore its final coordinates.
        let revealing = self.anim.take().filter(|a| !a.retracting).map(|a| a.to);
        self.docked.take().map(|d| d.expanded).or(revealing)
    }
    pub fn snap(
        &mut self,
        monitors: &[MonitorWork],
        rect: PinRect,
        signal: DragSignal,
        prefs: EdgeHidePrefs,
        dpi: u32,
        long_capture: bool,
    ) -> Option<PinRect> {
        let detect = if long_capture {
            detect_long_capture_edge
        } else {
            detect_snap_edge
        };
        self.docked = detect(monitors, rect, signal, prefs)
            .map(|(edge, work)| Docked::new(edge, peek_rect(edge, rect, work, dpi), work));
        self.docked.map(|d| d.offscreen())
    }
    pub fn reveal(&mut self, undock: bool, now: Instant) -> Option<(PinRect, PinRect)> {
        let dock = self.docked.as_mut()?;
        let target = (dock.offscreen(), dock.expanded);
        if undock {
            self.docked = None;
        } else {
            dock.revealed_at = Some(now);
        }
        Some(target)
    }
    // The caller checks drag ownership first. Never sample the cursor or
    // borrow editor state while still sliding or within the reveal grace time.
    pub fn retract(
        &mut self,
        now: Instant,
        keep_open: impl FnOnce(Docked) -> bool,
    ) -> Option<PinRect> {
        if self.animating() {
            return None;
        }
        let dock = self.docked.as_mut()?;
        if now.saturating_duration_since(dock.revealed_at?) < REVEAL_GRACE || keep_open(*dock) {
            return None;
        }
        dock.revealed_at = None;
        Some(dock.offscreen())
    }
    /// # Safety
    /// Use the owning UI thread and its dedicated slide timer. On failure
    /// the host places the final position immediately after releasing its borrow.
    pub unsafe fn start(
        &mut self,
        hwnd: HWND,
        timer: usize,
        from: PinRect,
        to: PinRect,
        retracting: bool,
    ) -> bool {
        self.anim = None;
        if from.x == to.x && from.y == to.y {
            let _ = KillTimer(Some(hwnd), timer);
            return false;
        }
        if SetTimer(Some(hwnd), timer, SLIDE_TICK_MS, None) == 0 {
            return false;
        }
        self.anim = Some(SlideAnim {
            from,
            to,
            started: Instant::now(),
            retracting,
        });
        true
    }
    /// # Safety
    /// Pass the same live HWND and timer as start. Stale ticks do not move it.
    pub unsafe fn tick(
        &mut self,
        hwnd: HWND,
        timer: usize,
        now: Instant,
    ) -> Option<(PinRect, bool)> {
        let Some(anim) = self.anim else {
            let _ = KillTimer(Some(hwnd), timer);
            return None;
        };
        let t = (now.saturating_duration_since(anim.started).as_secs_f32()
            / SLIDE_DURATION.as_secs_f32())
        .clamp(0.0, 1.0);
        if t >= 1.0 {
            self.anim = None;
            let _ = KillTimer(Some(hwnd), timer);
        }
        Some((
            interpolate(anim.from, anim.to, t),
            t >= 1.0 && anim.retracting,
        ))
    }
}

/// # Safety
/// Query a pin HWND on the owning UI thread.
pub unsafe fn window_pin_rect(hwnd: HWND) -> Option<PinRect> {
    let mut rc = RECT::default();
    GetWindowRect(hwnd, &mut rc).ok()?;
    Some(PinRect {
        x: rc.left,
        y: rc.top,
        width: rc.right.saturating_sub(rc.left).max(1) as u32,
        height: rc.bottom.saturating_sub(rc.top).max(1) as u32,
    })
}

/// # Safety
/// Sample on the pin UI thread.
pub unsafe fn cursor_pos() -> Option<POINT> {
    let mut pt = POINT::default();
    GetCursorPos(&mut pt).ok().map(|()| pt)
}
/// # Safety
/// Release all motion borrows before moving the pin; SetWindowPos may reenter.
pub unsafe fn place_immediate(hwnd: HWND, rect: PinRect) {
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

const MAX_MONITORS: usize = 64;

// Never enumerate displays per mouse move. Recheck actual monitor geometry on release.
pub fn begin_drag(rect: Option<PinRect>, cursor: Option<(i32, i32)>) -> DragTracker {
    let now = Instant::now();
    let mut tracker = DragTracker::new(rect, outer_monitors());
    if let Some(pt) = cursor {
        tracker.push(pt, now);
    }
    tracker
}

pub fn outer_monitors() -> Vec<MonitorWork> {
    let mut out: Vec<MonitorWork> = Vec::with_capacity(4);
    unsafe extern "system" fn visit(
        hmon: HMONITOR,
        _: HDC,
        _: *mut RECT,
        lp: LPARAM,
    ) -> windows::core::BOOL {
        let out = &mut *(lp.0 as *mut Vec<MonitorWork>);
        if out.len() >= MAX_MONITORS {
            return false.into();
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let to_pin = |r: RECT| PinRect {
                x: r.left,
                y: r.top,
                width: r.right.saturating_sub(r.left).max(0) as u32,
                height: r.bottom.saturating_sub(r.top).max(0) as u32,
            };
            out.push(MonitorWork {
                monitor: to_pin(info.rcMonitor),
                work: to_pin(info.rcWork),
            });
        }
        true.into()
    }
    // Enumeration is synchronous; the callback cannot outlive out.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM(&mut out as *mut Vec<MonitorWork> as isize),
        );
    }
    out
}

#[cfg(test)]
#[path = "pin_edge_window_tests.rs"]
mod tests;
