//! One-step wheel transport bound to selection targets; no pointer movement, focus stealing, broadcast, or assumption that message success means scrolling.
use super::Region;
use crate::long_capture::Axis;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{SetLastError, ERROR_SUCCESS};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

const OVERLAY: windows::core::PCWSTR = windows::core::w!("Otter.LongCapture.Excluded");
pub(in crate::desktop) unsafe fn mark_overlay(hwnd: HWND) -> windows::core::Result<()> {
    SetPropW(hwnd, OVERLAY, Some(HANDLE(hwnd.0)))
}
unsafe fn our_overlay(hwnd: HWND) -> bool {
    let mut pid = 0;
    let mut affinity = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    pid == GetCurrentProcessId()
        && GetPropW(hwnd, OVERLAY).0 == hwnd.0
        && GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok()
        && affinity == WDA_EXCLUDEFROMCAPTURE.0
}
// When both outside margins are narrow the HUD can cover a probe. Only skip
// our own excluded surfaces; another pin or a foreign occluder still pauses.
unsafe fn visible_root(point: POINT, expected: isize) -> bool {
    let mut root = GetAncestor(WindowFromPoint(point), GA_ROOT);
    if root.0 as isize == expected {
        return true;
    }
    if !our_overlay(root) {
        return false;
    }
    for _ in 0..256 {
        let Ok(next) = GetWindow(root, GW_HWNDNEXT) else {
            return false;
        };
        root = next;
        if root.0 as isize == expected {
            return true;
        }
        if !IsWindowVisible(root).as_bool() || IsIconic(root).as_bool() || our_overlay(root) {
            continue;
        }
        let mut r = RECT::default();
        if GetWindowRect(root, &mut r).is_err()
            || (point.x >= r.left && point.x < r.right && point.y >= r.top && point.y < r.bottom)
        {
            return false;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    window: isize,
    root: isize,
    process: u32,
    thread: u32,
    bounds: (i32, i32, i32, i32),
    child_bounds: (i32, i32, i32, i32),
    dpi: u32,
}
/// Retain only identifiers/physical coordinates, not HWND ownership; revalidate every operation, without cross-thread UI state.
#[derive(Clone)]
pub struct Target {
    identity: Identity,
    selection: Region,
    point: (i32, i32),
    region: Region,
}
fn center(region: Region) -> Result<(i32, i32), String> {
    if region.width <= 0 || region.height <= 0 {
        return Err("Invalid scroll region".into());
    }
    region
        .left
        .checked_add(region.width)
        .ok_or("Scroll region overflow")?;
    region
        .top
        .checked_add(region.height)
        .ok_or("Scroll region overflow")?;
    let x = region
        .left
        .checked_add(region.width / 2)
        .ok_or("Scroll point overflow")?;
    let y = region
        .top
        .checked_add(region.height / 2)
        .ok_or("Scroll point overflow")?;
    // WM_MOUSE(W)HEEL coordinates are signed 16-bit; reject truncation into another monitor.
    i16::try_from(x).map_err(|_| "Scroll point exceeds message coordinate range")?;
    i16::try_from(y).map_err(|_| "Scroll point exceeds message coordinate range")?;
    Ok((x, y))
}
unsafe fn identity(window: HWND) -> Result<Identity, String> {
    if !IsWindow(Some(window)).as_bool() {
        return Err("Scroll target closed".into());
    }
    let root = GetAncestor(window, GA_ROOT);
    if !IsWindowVisible(root).as_bool()
        || !IsWindowVisible(window).as_bool()
        || !IsWindowEnabled(window).as_bool()
    {
        return Err("Scroll target unavailable".into());
    }
    let mut process = 0;
    let thread = GetWindowThreadProcessId(window, Some(&mut process));
    if process == 0 || thread == 0 {
        return Err("Scroll target identity unavailable".into());
    }
    // GetWindowRect can include invisible resize margins. Use the same
    // physical frame the picker displays, not the shadow outside it.
    let rect = crate::desktop::capture_windows::eligible_bounds(root)
        .ok_or("Scroll target is not visible")?;
    let mut child = RECT::default();
    GetWindowRect(window, &mut child).map_err(|error| error.to_string())?;
    Ok(Identity {
        window: window.0 as isize,
        root: root.0 as isize,
        process,
        thread,
        bounds: (rect.left, rect.top, rect.right, rect.bottom),
        child_bounds: (child.left, child.top, child.right, child.bottom),
        dpi: windows::Win32::UI::HiDpi::GetDpiForWindow(window),
    })
}
fn message(axis: Axis, forward: bool, point: (i32, i32)) -> (u32, WPARAM, LPARAM) {
    let (msg, delta) = match axis {
        Axis::Vertical => (WM_MOUSEWHEEL, -120i16),
        Axis::Horizontal => (WM_MOUSEHWHEEL, 120i16),
    };
    let delta = if forward { delta } else { -delta };
    let wp = WPARAM((u32::from(delta as u16) << 16) as usize);
    let lp = LPARAM(
        (u32::from(point.0 as i16 as u16) | (u32::from(point.1 as i16 as u16) << 16)) as isize,
    );
    (msg, wp, lp)
}
fn send_checked(
    target: &Target,
    current: Identity,
    caller_thread: u32,
    cancel: &AtomicBool,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Scroll cancelled".into());
    }
    if target.identity != current {
        return Err("Scroll target changed or moved".into());
    }
    // Same-thread SendMessageTimeout ignores timeouts; forbid this path rather than claiming timeout protection remains.
    if current.thread == caller_thread {
        return Err("Scroll target must use a different thread".into());
    }
    send()?;
    if cancel.load(Ordering::Acquire) {
        return Err("Scroll cancelled after delivery".into());
    }
    Ok(())
}
pub(in crate::desktop) const TARGET_COVERED: &str = "Long capture target region is covered";
pub(in crate::desktop) const OUTSIDE_TARGET: &str =
    "Scroll region must stay inside one target window";

// Intersect only: never read a pixel outside the user's original selection.
fn bounded_region(
    region: Region,
    bounds: (i32, i32, i32, i32),
    tolerance: i32,
) -> Result<Region, String> {
    let (l, t, r, b) = bounds;
    let right = region
        .left
        .checked_add(region.width)
        .ok_or(OUTSIDE_TARGET)?;
    let bottom = region
        .top
        .checked_add(region.height)
        .ok_or(OUTSIDE_TARGET)?;
    let left = region.left.max(l);
    let top = region.top.max(t);
    if left >= right.min(r)
        || top >= bottom.min(b)
        || l.saturating_sub(region.left) > tolerance
        || t.saturating_sub(region.top) > tolerance
        || right.saturating_sub(r) > tolerance
        || bottom.saturating_sub(b) > tolerance
    {
        return Err(OUTSIDE_TARGET.into());
    }
    Ok(Region {
        left,
        top,
        width: right.min(r) - left,
        height: bottom.min(b) - top,
    })
}
pub(in crate::desktop) const DELIVERY_FAILED: &str = "Scroll delivery failed or timed out";

fn settle_navigation(
    axis: Axis,
    cancel: &AtomicBool,
    bound_window: impl FnOnce() -> Result<HWND, String>,
) -> Result<(), String> {
    let paint = std::time::Duration::from_millis(48);
    if axis == Axis::Vertical {
        return super::wait(cancel, paint);
    }
    // Chromium drops a vertical wheel with the last horizontal GetMessageTime
    // as diagonal noise. Synchronous sends don't advance a quiet receiver's
    // queue clock. Split the existing paint interval around a queued no-op:
    // a fresh timestamp first, then time to dequeue it even on a fast turn.
    // Never post the wheel itself: it must stay bounded and single-shot.
    super::wait(cancel, paint / 2)?;
    let window = bound_window()?;
    unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) }
        .map_err(|e| format!("Scroll axis separation failed: {e}"))?;
    super::wait(cancel, paint / 2)
}

fn probe_axis(start: i32, length: i32) -> [i32; 3] {
    // Interior witnesses avoid treating window borders as content. Bind/relocate validate the end.
    let inset = (length / 16).min(8);
    [
        start + inset,
        start + length / 2,
        start + length - 1 - inset,
    ]
}

impl Target {
    pub(in crate::desktop) fn bounds(&self) -> (i32, i32, i32, i32) {
        let (l, t, r, b) = self.identity.bounds;
        let (x, y, u, v) = self.identity.child_bounds;
        // A selection wholly inside a child (e.g. a browser renderer) must
        // not walk into adjacent browser chrome as its center moves.
        let initial = self.selection;
        if initial.left >= x
            && initial.top >= y
            && initial.left.saturating_add(initial.width) <= u
            && initial.top.saturating_add(initial.height) <= v
        {
            (l.max(x), t.max(y), r.min(u), b.min(v))
        } else {
            (l, t, r, b)
        }
    }
    pub(in crate::desktop) fn root(&self) -> isize {
        self.identity.root
    }
    /// Notifications provide sampling hints only; unrelated child windows under the same root cannot reauthorize targets.
    pub(in crate::desktop) fn accepts_point(&self, point: POINT) -> Result<bool, String> {
        self.validate()?;
        unsafe {
            let hit = WindowFromPoint(point);
            let bound = HWND(self.identity.window as *mut _);
            Ok(GetAncestor(hit, GA_ROOT).0 as isize == self.identity.root
                && (hit == bound || IsChild(bound, hit).as_bool()))
        }
    }
    /// Update only physical wheel coordinates within the same target; never re-hit-test/authorize another window.
    pub fn relocate(&self, region: Region) -> Result<Option<Self>, String> {
        self.validate()?;
        self.region_target(region)
    }
    fn region_target(&self, region: Region) -> Result<Option<Self>, String> {
        if region.width <= 0 || region.height <= 0 {
            return Err("Invalid moved viewfinder".into());
        }
        let moved_right = region
            .left
            .checked_add(region.width)
            .ok_or("Viewfinder coordinate overflow")?;
        let moved_bottom = region
            .top
            .checked_add(region.height)
            .ok_or("Viewfinder coordinate overflow")?;
        let (left, top, right, bottom) = self.bounds();
        if region.left < left || region.top < top || moved_right > right || moved_bottom > bottom {
            return Ok(None);
        }
        let Ok(mid) = center(region) else {
            return Ok(None);
        };
        // A pan moves the crop, not the scrollable element. Keep the selected
        // hit independently per axis while it remains within the crop. Moving
        // both coordinates to the new center can route the next vertical wheel
        // into a non-scrolling rail in the very same HWND (and vice versa).
        let original = center(self.selection)?;
        let keep = |range: std::ops::Range<i32>, first, previous, fallback| {
            [first, previous]
                .into_iter()
                .find(|p| range.contains(p))
                .unwrap_or(fallback)
        };
        let point = (
            keep(region.left..moved_right, original.0, self.point.0, mid.0),
            keep(region.top..moved_bottom, original.1, self.point.1, mid.1),
        );
        Ok(Some(Self {
            identity: self.identity,
            selection: self.selection,
            point,
            region,
        }))
    }
    pub fn validate(&self) -> Result<(), String> {
        let current = unsafe { identity(HWND(self.identity.window as *mut _))? };
        if current != self.identity {
            Err("Scroll target changed or moved".into())
        } else {
            Ok(())
        }
    }
    pub(super) fn validate_sample(&self) -> Result<(), String> {
        self.validate()?;
        self.check_visible_region()
    }
    fn check_visible_region(&self) -> Result<(), String> {
        // Desktop pixels are composited. Probe the center first, then the edges and corners;
        // a differing root is enough to reject, but passing is not proof of full visibility.
        let same_root = |x, y| unsafe { visible_root(POINT { x, y }, self.identity.root) };
        let (x, y) = self.point;
        if !same_root(x, y) {
            return Err(TARGET_COVERED.into());
        }
        let xs = probe_axis(self.region.left, self.region.width);
        let ys = probe_axis(self.region.top, self.region.height);
        for (row, py) in ys.into_iter().enumerate() {
            if row > 0 && py == ys[row - 1] {
                continue;
            }
            for (column, px) in xs.into_iter().enumerate() {
                if (px, py) == (x, y) || (column > 0 && px == xs[column - 1]) {
                    continue;
                }
                if !same_root(px, py) {
                    return Err(TARGET_COVERED.into());
                }
            }
        }
        Ok(())
    }
    /// Bind after user selection confirmation but before showing scrolling-capture controls; Otter itself cannot be a scroll target.
    pub fn bind(region: Region) -> Result<Self, String> {
        // Existing frozen images cannot be clipped without also cropping their pixels.
        Self::bind_with_tolerance(region, 0)
    }
    pub(in crate::desktop) fn region(&self) -> Region {
        self.region
    }
    pub(super) fn bind_recording(region: Region) -> Result<Self, String> {
        Self::bind_with_tolerance(region, 16)
    }
    fn bind_with_tolerance(region: Region, tolerance: i32) -> Result<Self, String> {
        let point = center(region)?;
        unsafe {
            let window = WindowFromPoint(POINT {
                x: point.0,
                y: point.1,
            });
            let identity = identity(window)?;
            if identity.process == GetCurrentProcessId() {
                return Err("Cannot auto-scroll an Otter window".into());
            }
            let region = bounded_region(region, identity.bounds, tolerance)?;
            let point = center(region)?;
            // Do not retarget an adjacent child when clipping shifts the wheel point.
            if WindowFromPoint(POINT {
                x: point.0,
                y: point.1,
            }) != window
            {
                return Err(TARGET_COVERED.into());
            }
            Ok(Self {
                identity,
                selection: region,
                point,
                region,
            })
        }
    }
    /// Call only from independent workers. Send one notch at a time, without privilege escalation, retries, or forwarding to parents.
    /// Success proves only message delivery; subsequent screenshot analysis must still determine actual movement.
    pub fn step(&self, axis: Axis, forward: bool, cancel: &AtomicBool) -> Result<(), String> {
        self.step_at(self.point, axis, forward, cancel)
    }
    // Moving the recording crop must not retarget input to a footer or a
    // non-scrolling rail. Keep the original confirmed hit even outside the
    // new crop, and check both locations before the one permitted delivery.
    pub(super) fn navigate(
        &self,
        axis: Axis,
        forward: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let sent = self.step_at(center(self.selection)?, axis, forward, cancel);
        // A timed-out horizontal wheel may still have reached the receiver.
        if let Err(error) = &sent {
            if axis != Axis::Horizontal || !error.starts_with(DELIVERY_FAILED) {
                return sent;
            }
        }
        settle_navigation(axis, cancel, || {
            self.validate()?;
            Ok(HWND(self.identity.window as *mut _))
        })?;
        sent
    }
    fn step_at(
        &self,
        point: (i32, i32),
        axis: Axis,
        forward: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Scroll cancelled".into());
        }
        unsafe {
            let window = HWND(self.identity.window as *mut _);
            let current = identity(window)?;
            let (msg, wp, lp) = message(axis, forward, point);
            send_checked(self, current, GetCurrentThreadId(), cancel, || {
                self.check_visible_region()?;
                if point != self.point {
                    let hit = POINT {
                        x: point.0,
                        y: point.1,
                    };
                    let child = WindowFromPoint(hit);
                    // A sibling can cover the old hit without changing the
                    // root or any of the probes inside the new crop.
                    if !visible_root(hit, current.root)
                        || (GetAncestor(child, GA_ROOT).0 as isize == current.root
                            && child != window
                            && !IsChild(window, child).as_bool())
                    {
                        return Err(TARGET_COVERED.into());
                    }
                }
                SetLastError(ERROR_SUCCESS);
                let result = SendMessageTimeoutW(
                    window,
                    msg,
                    wp,
                    lp,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                    150,
                    None,
                );
                if result.0 == 0 {
                    let code = GetLastError().0;
                    Err(format!("{DELIVERY_FAILED} ({code})"))
                } else {
                    Ok(())
                }
            })
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_scroll_tests.rs"]
mod tests;
