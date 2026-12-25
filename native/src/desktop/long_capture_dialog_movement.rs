//! Four-way viewfinder commands and UI reference coordinates; commit candidate coordinates only after worker acceptance.
use super::*;
use std::collections::VecDeque;
const QUEUED_MOVES: usize = 16;
pub(super) struct State {
    region: Cell<Region>,
    pending: Cell<Option<Region>>,
    queued: RefCell<VecDeque<(usize, Region)>>,
}
impl State {
    pub fn region(&self) -> Region {
        self.region.get()
    }
    pub fn new(region: Region) -> Self {
        Self {
            region: Cell::new(region),
            pending: Cell::new(None),
            queued: RefCell::new(VecDeque::new()),
        }
    }
    pub fn completed(&self, completion: &Completion) -> bool {
        let Some(candidate) = self.pending.take() else {
            return false;
        };
        let accepted = matches!(
            completion,
            Completion::Append(Ok(Append::Added { .. } | Append::Duplicate))
                | Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Added { .. }
                    | crate::long_capture::SpatialAppend::Duplicate))
        );
        if accepted {
            self.region.set(candidate);
        } else {
            self.queued.borrow_mut().clear();
        }
        accepted
    }
    pub fn queued(&self) -> bool {
        !self.queued.borrow().is_empty()
    }
    pub fn cancel(&self) {
        self.queued.borrow_mut().clear();
    }
}
// The crop changes only when the worker accepts the step. The panoramic
// sidecar will refresh with the new minimap, never with stale geometry.
pub(super) unsafe fn commit(hwnd: HWND, input: &Input, completion: &Completion) -> Result<bool> {
    let moved = input.movement.completed(completion);
    if moved {
        if let Some(outline) = input.outline.borrow().as_ref() {
            outline.position(input.movement.region())?;
        }
        if !input.recording.has_panoramic() {
            overlay::refresh(hwnd);
        }
    }
    Ok(moved)
}
pub(super) unsafe fn controls(hwnd: HWND, input: &Input, busy: bool) {
    let allowed = !input.finish.pending()
        && !input.recording.finalized()
        && (!busy || input.recording.running())
        && input.movement.queued.borrow().len() < QUEUED_MOVES
        && !input.automatic.borrow().running()
        && input.job.borrow().can_move();
    for id in 108..=111 {
        if let Ok(control) = GetDlgItem(Some(hwnd), id) {
            let enabled = if input.recording.has_panoramic() {
                overlay::navigation::allowed(input, id as usize)
            } else {
                allowed
            };
            let _ = EnableWindow(control, enabled);
        }
    }
}
pub(super) unsafe fn dispatch(hwnd: HWND, input: &Input, command: usize) {
    if input.recording.has_panoramic() {
        return overlay::navigation::click(hwnd, input, command);
    }
    dispatch_with(hwnd, input, command, desktop());
}
unsafe fn desktop() -> Region {
    Region {
        left: GetSystemMetrics(SM_XVIRTUALSCREEN),
        top: GetSystemMetrics(SM_YVIRTUALSCREEN),
        width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
        height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
    }
}
// Stay inside both the originally bound root and the virtual screen. The
// worker revalidates identity and occlusion before committing this candidate.
pub(super) unsafe fn pan(
    hwnd: HWND,
    input: &Input,
    command: usize,
) -> std::result::Result<(), &'static str> {
    let (l, t, r, b) = input
        .recording
        .target_bounds()
        .ok_or("long-capture-sample-failed")?;
    let screen = desktop();
    let left = l.max(screen.left);
    let top = t.max(screen.top);
    let limit = Region {
        left,
        top,
        width: r
            .min(screen.left.saturating_add(screen.width))
            .saturating_sub(left),
        height: b
            .min(screen.top.saturating_add(screen.height))
            .saturating_sub(top),
    };
    let risk = input.recording.minimap.borrow().as_ref().is_some_and(|m| {
        m.exposure.active_pending > 0 && m.frame_count == input.job.borrow().snapshot().frame_count
    });
    let step = planned_step(input.movement.region(), command, limit, true, risk)
        .ok_or("long-capture-nav-boundary")?;
    move_to(hwnd, input, step)
}
unsafe fn dispatch_with(hwnd: HWND, input: &Input, command: usize, desktop: Region) {
    let allowed = {
        let job = input.job.borrow();
        !input.finish.pending()
            && !input.recording.finalized()
            && job.can_move()
            && (!job.is_pending() || input.recording.running())
            && !input.automatic.borrow().running()
    };
    if !allowed {
        return;
    }
    if input.job.borrow().is_pending() || input.movement.queued() {
        let mut queued = input.movement.queued.borrow_mut();
        if (108..=111).contains(&command) && queued.len() < QUEUED_MOVES {
            queued.push_back((command, desktop));
        }
        drop(queued);
        controls(hwnd, input, true);
        return;
    }
    begin(hwnd, input, command, desktop);
}
// Periodic capture and previews share one worker; retain clicks first and prioritize user movement when idle.
pub(super) unsafe fn drive(hwnd: HWND, input: &Input) {
    if !input.recording.running() || input.finish.pending() {
        if input.movement.queued() {
            input.movement.cancel();
            controls(hwnd, input, input.job.borrow().is_pending());
        }
        return;
    }
    while !input.job.borrow().is_pending() {
        let request = input.movement.queued.borrow_mut().pop_front();
        let Some((command, desktop)) = request else {
            break;
        };
        begin(hwnd, input, command, desktop);
    }
    if !input.job.borrow().is_pending() {
        controls(hwnd, input, false);
    }
}
unsafe fn begin(hwnd: HWND, input: &Input, command: usize, desktop: Region) {
    if let Some(step) = candidate(input.movement.region(), command, desktop) {
        if let Err(key) = move_to(hwnd, input, step) {
            status(hwnd, tr(key));
        }
    }
}
unsafe fn move_to(
    hwnd: HWND,
    input: &Input,
    (candidate, dx, dy): (Region, i32, i32),
) -> std::result::Result<(), &'static str> {
    input
        .job
        .borrow_mut()
        .move_capture(dx, dy)
        .map_err(|_| "long-capture-sample-failed")?;
    input.movement.pending.set(Some(candidate));
    waiting(hwnd, input);
    Ok(())
}
fn candidate(region: Region, command: usize, desktop: Region) -> Option<(Region, i32, i32)> {
    bounded_step(region, command, desktop, false)
}
fn bounded_step(
    region: Region,
    command: usize,
    desktop: Region,
    panoramic: bool,
) -> Option<(Region, i32, i32)> {
    planned_step(region, command, desktop, panoramic, false)
}
fn planned_step(
    region: Region,
    command: usize,
    desktop: Region,
    panoramic: bool,
    risk: bool,
) -> Option<(Region, i32, i32)> {
    let (horizontal, sign) = match command {
        108 => (false, -1),
        109 => (true, -1),
        110 => (true, 1),
        111 => (false, 1),
        _ => return None,
    };
    let (length, position, minimum, extent) = if horizontal {
        (region.width, region.left, desktop.left, desktop.width)
    } else {
        (region.height, region.top, desktop.top, desktop.height)
    };
    if length <= 1 || extent < length {
        return None;
    }
    let maximum = i64::from(minimum) + i64::from(extent) - i64::from(length);
    if i64::from(position) < i64::from(minimum) || i64::from(position) > maximum {
        return None;
    }
    let normal = (length / 5).clamp(1, 64);
    // Only after confirming the page is stationary: collect a short remaining
    // footer in one exposure, retaining at least two thirds of the last view.
    let remaining = maximum - i64::from(position);
    let step = if risk {
        (normal / 2).max(1)
    } else if panoramic
        && command == 111
        && length / 5 >= 64
        && remaining <= i64::from((length / 3).min(192))
    {
        remaining as i32
    } else {
        normal
    };
    let destination =
        (i64::from(position) + i64::from(sign * step)).clamp(i64::from(minimum), maximum);
    let delta = i32::try_from(destination - i64::from(position)).ok()?;
    if delta == 0 {
        return None;
    }
    let destination = i32::try_from(destination).ok()?;
    let candidate = if horizontal {
        Region {
            left: destination,
            ..region
        }
    } else {
        Region {
            top: destination,
            ..region
        }
    };
    // Check the *whole* post-step footprint, including the stationary axis.
    let inside = |start: i32, length: i32, min: i32, extent: i32| {
        length > 0
            && start >= min
            && i64::from(start) + i64::from(length) <= i64::from(min) + i64::from(extent)
    };
    if !inside(candidate.left, candidate.width, desktop.left, desktop.width)
        || !inside(candidate.top, candidate.height, desktop.top, desktop.height)
    {
        return None;
    }
    Some((
        candidate,
        if horizontal { delta } else { 0 },
        if horizontal { 0 } else { delta },
    ))
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_dialog_movement_tests.rs"]
mod tests;
