//! Workers own capture regions/candidates; failed/cancelled candidate capture updates neither regions nor scroll targets.
use super::*;
use crate::long_capture::CaptureSource;
use std::sync::atomic::AtomicBool;
pub(super) struct Source {
    pub(super) gate: SampleGate,
    region: Region,
    axis: Axis,
    target: Option<scroll::Target>,
    pending: Option<(Region, Option<scroll::Target>)>,
    remaining: u32,
    layout: Option<(i32, i32, i32, i32, i32)>,
}
impl Source {
    pub fn new(region: Region, axis: Axis, target: Option<scroll::Target>) -> Self {
        Self {
            gate: Default::default(),
            region,
            axis,
            target,
            pending: None,
            remaining: 511,
            layout: None,
        }
    }
    pub fn recording(region: Region, target: scroll::Target) -> Self {
        Self {
            layout: Some(layout()),
            ..Self::new(region, Axis::Vertical, Some(target))
        }
    }
    fn validate_layout(&self) -> Result<(), String> {
        if self.layout.is_some_and(|expected| expected != layout()) {
            return Err("Screen layout changed during recording".into());
        }
        Ok(())
    }
    fn validate(&self) -> Result<(), String> {
        self.validate_layout()?;
        if let Some(target) = &self.target {
            target.validate()?;
        }
        Ok(())
    }
    fn prepare_with(
        &mut self,
        movement: (i32, i32),
        cancel: &AtomicBool,
        desktop: Region,
        sample: impl FnOnce(Region, Option<&scroll::Target>, &AtomicBool) -> Result<Frame, String>,
    ) -> Result<Frame, String> {
        self.pending = None;
        check(cancel)?;
        self.validate()?;
        let candidate = translated(self.region, movement, desktop)?;
        let target = self
            .target
            .as_ref()
            .map(|target| target.relocate(candidate))
            .transpose()?
            .flatten();
        // Continuous sampling must never escape the selected window. Only
        // explicit, one-shot manual capture can relinquish its scroll target.
        if self.layout.is_some() && self.target.is_some() && target.is_none() {
            return Err(scroll::TARGET_COVERED.into());
        }
        capture_headroom(candidate)?;
        let stamp = self.gate.generation()?;
        let frame = sample(candidate, target.as_ref(), cancel)?;
        self.gate.verify(stamp)?;
        check(cancel)?;
        // Manual fallback still revalidates old targets; replace bindings only after successful candidate commit.
        self.validate()?;
        if frame.dimensions() != (candidate.width as u32, candidate.height as u32) {
            return Err("Moved capture dimensions changed".into());
        }
        self.pending = Some((candidate, target));
        Ok(frame)
    }
}
impl CaptureSource for Source {
    fn can_scroll(&self) -> bool {
        self.target.is_some() && self.layout.is_none()
    }
    fn can_move(&self) -> bool {
        true
    }
    fn navigate(
        &mut self,
        axis: Axis,
        forward: bool,
        cancel: &AtomicBool,
    ) -> Result<Frame, String> {
        check(cancel)?;
        let stamp = self.gate.generation()?;
        self.validate_layout()?;
        let target = self.target.as_ref().ok_or("Scroll source unavailable")?;
        if self.layout.is_none() || self.remaining == 0 {
            return Err("Panoramic scroll unavailable or exhausted".into());
        }
        capture_headroom(self.region)?;
        self.gate.verify(stamp)?;
        self.remaining -= 1;
        if let Err(error) = target.navigate(axis, forward, cancel) {
            // A timeout does not tell us whether the wheel arrived. Only a still
            // valid binding may return to passive observation, never a retry.
            if error.starts_with(scroll::DELIVERY_FAILED) {
                check(cancel)?;
                self.gate.verify(stamp)?;
                self.validate_layout()?;
                target.validate_sample()?;
            }
            return Err(error);
        }
        // Give the target a paint cycle. Ordinary passive polling captures the
        // tail of smooth scrolling; never re-send a wheel on a failed match.
        wait(cancel, std::time::Duration::from_millis(48))?;
        self.gate.verify(stamp)?;
        let frame = self.capture(CaptureMode::Current, cancel)?;
        self.gate.verify(stamp)?;
        Ok(frame)
    }
    fn capture(&mut self, mode: CaptureMode, cancel: &AtomicBool) -> Result<Frame, String> {
        check(cancel)?;
        self.validate_layout()?;
        if mode == CaptureMode::Current {
            capture_headroom(self.region)?;
            let stamp = self.gate.generation()?;
            let frame = capture_bound(self.region, self.target.as_ref(), cancel)?;
            self.gate.verify(stamp)?;
            self.validate_layout()?;
            return Ok(frame);
        }
        if self.layout.is_some() {
            return Err("Recording source does not send input".into());
        }
        let target = self.target.as_ref().ok_or("Scroll source unavailable")?;
        if self.remaining == 0 {
            return Err("Long capture scroll attempt limit reached".into());
        }
        capture_headroom(self.region)?;
        self.remaining -= 1; // Delivered input counts even if it later fails; never resend automatically.
        target.step(self.axis, mode == CaptureMode::ScrollForward, cancel)?;
        settle(cancel)?;
        sample(self.region, Some(target), cancel)
    }
    fn prepare_move(&mut self, movement: (i32, i32), cancel: &AtomicBool) -> Result<Frame, String> {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let desktop = unsafe {
            Region {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        };
        if self.layout.is_some() {
            // A recording pan sends no wheel. Use the same guarded read as
            // passive capture: a blinking caret must not stop the session.
            // Registration still has to accept the overlap before finish_move.
            self.prepare_with(movement, cancel, desktop, capture_bound)
        } else {
            self.prepare_with(movement, cancel, desktop, sample)
        }
    }
    fn finish_move(&mut self, accepted: bool) {
        if let Some((region, target)) = self.pending.take() {
            if accepted {
                self.region = region;
                self.target = target;
            }
        }
    }
}
fn layout() -> (i32, i32, i32, i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
            GetSystemMetrics(SM_CMONITORS),
        )
    }
}
fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("Long capture cancelled".into())
    } else {
        Ok(())
    }
}
fn sample(
    region: Region,
    target: Option<&scroll::Target>,
    cancel: &AtomicBool,
) -> Result<Frame, String> {
    stable::sample(
        cancel,
        || capture_bound(region, target, cancel),
        || wait(cancel, std::time::Duration::from_millis(60)),
    )
}
fn capture_bound(
    region: Region,
    target: Option<&scroll::Target>,
    cancel: &AtomicBool,
) -> Result<Frame, String> {
    if let Some(target) = target {
        target.validate_sample()?;
    }
    let frame = capture(region, cancel)?;
    if let Some(target) = target {
        target.validate_sample()?;
    }
    Ok(frame)
}
fn translated(region: Region, movement: (i32, i32), desktop: Region) -> Result<Region, String> {
    super::super::capture::validate_region(region.left, region.top, region.width, region.height)
        .map_err(|e| e.to_string())?;
    if movement.0.unsigned_abs() >= region.width as u32
        || movement.1.unsigned_abs() >= region.height as u32
    {
        return Err("Viewfinder movement must retain overlap".into());
    }
    let candidate = Region {
        left: region
            .left
            .checked_add(movement.0)
            .ok_or("Viewfinder coordinate overflow")?,
        top: region
            .top
            .checked_add(movement.1)
            .ok_or("Viewfinder coordinate overflow")?,
        ..region
    };
    super::super::capture::validate_region(
        candidate.left,
        candidate.top,
        candidate.width,
        candidate.height,
    )
    .map_err(|e| e.to_string())?;
    let right = i64::from(desktop.left) + i64::from(desktop.width);
    let bottom = i64::from(desktop.top) + i64::from(desktop.height);
    if desktop.width <= 0
        || desktop.height <= 0
        || candidate.left < desktop.left
        || candidate.top < desktop.top
        || i64::from(candidate.left) + i64::from(candidate.width) > right
        || i64::from(candidate.top) + i64::from(candidate.height) > bottom
    {
        return Err("Moved viewfinder exceeds virtual desktop".into());
    }
    Ok(candidate)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_source_owner_tests.rs"]
mod tests;
