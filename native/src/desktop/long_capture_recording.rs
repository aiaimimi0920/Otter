//! UI owner for user drag/scroll recording; original SessionJob retains exclusive pixels, periodic capture, and stitching.
use super::*;
use otter_core::long_capture::recording_schedule as schedule;
use std::time::Instant;
#[path = "long_capture_recording_hook.rs"]
mod hook;
use schedule::{Action, Phase, Recovery, Schedule};

pub(super) struct State {
    enabled: bool,
    target: Option<long_capture_source::scroll::Target>,
    schedule: RefCell<Schedule>,
    hook: RefCell<Option<hook::Hook>>,
    preview_due: Cell<bool>,
    refinements: Cell<u64>,
    covered: Cell<bool>,
    recovering: Cell<bool>,
    pub(super) overlay_layout: Cell<Option<overlay::LayoutKey>>,
    pub(super) trim: overlay::trim::State,
    pub(super) nav: overlay::navigation::State,
    panoramic_prefs: Cell<Option<otter_core::wave3_prefs::LongCapturePrefs>>,
    pub(super) minimap: RefCell<Option<crate::long_capture::PanoramicMinimap>>,
}
impl State {
    pub fn new(target: Option<long_capture_source::scroll::Target>) -> Self {
        Self {
            enabled: target.is_some(),
            target,
            schedule: RefCell::new(Schedule::default()),
            hook: RefCell::new(None),
            preview_due: Cell::new(true),
            refinements: Cell::new(0),
            covered: Cell::new(false),
            recovering: Cell::new(false),
            overlay_layout: Cell::new(None),
            nav: Default::default(),
            trim: Default::default(),
            panoramic_prefs: Cell::new(None),
            minimap: RefCell::new(None),
        }
    }
    pub fn with_panoramic(self, prefs: otter_core::wave3_prefs::LongCapturePrefs) -> Self {
        self.panoramic_prefs.set(Some(prefs));
        self
    }
    pub fn has_panoramic(&self) -> bool {
        self.panoramic_prefs.get().is_some()
    }
    pub fn panoramic_prefs(&self) -> otter_core::wave3_prefs::LongCapturePrefs {
        self.panoramic_prefs.get().unwrap_or_default()
    }
    pub fn set_panoramic_prefs(&self, prefs: otter_core::wave3_prefs::LongCapturePrefs) {
        if self.panoramic_prefs().crop_mode != prefs.crop_mode {
            if let Some(map) = self.minimap.borrow_mut().as_mut() {
                map.detail = None;
            }
        }
        self.panoramic_prefs.set(Some(prefs));
    }
    pub fn can_navigate(&self) -> bool {
        self.has_panoramic()
            && self.running()
            && !self.covered.get()
            && !self.schedule.borrow().limited(Instant::now())
    }
    pub fn target_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        self.target.as_ref().map(|t| t.bounds())
    }
    pub fn verify_navigation(&self) {
        self.schedule.borrow_mut().verify_navigation(Instant::now());
    }
    // A return step can be projected immediately on the current map. Keep
    // its pixels, coverage, crop and frame_count together until Preview;
    // never project a newly expanded envelope using the old scale/origin.
    fn advance_viewport(&self, x: i64, y: i64) -> bool {
        let mut map = self.minimap.borrow_mut();
        let Some(mm) = map.as_mut() else { return false };
        let (old_x, old_y, w, h) = mm.active_viewport;
        let (width, height) = mm.envelope_size;
        if (x, y) == (old_x, old_y)
            || x < mm.image.x
            || y < mm.image.y
            || x - mm.image.x + i64::from(w) > i64::from(width)
            || y - mm.image.y + i64::from(h) > i64::from(height)
        {
            return false;
        }
        mm.active_viewport = (x, y, w, h);
        true
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn running(&self) -> bool {
        self.schedule.borrow().phase() == Phase::Recording
    }
    pub fn finalized(&self) -> bool {
        self.schedule.borrow().phase() == Phase::Finished
    }
    pub fn cancel(&self) {
        self.trim.end(false);
        self.nav.clear();
        self.nav.surface.borrow_mut().take();
        self.covered.set(false);
        self.recovering.set(false);
        self.overlay_layout.set(None);
        self.hook.borrow_mut().take();
        self.schedule.borrow_mut().cancel();
        self.preview_due.set(false);
    }
    pub fn stop(&self) {
        self.trim.end(false);
        self.nav.clear();
        self.covered.set(false);
        self.recovering.set(false);
        self.hook.borrow_mut().take();
        self.schedule.borrow_mut().stop();
    }
}
pub(super) unsafe fn start(hwnd: HWND, input: &Input) {
    let state = &input.recording;
    let Some(target) = &state.target else {
        return;
    };
    if input.finish.pending() || input.job.borrow().is_pending() || state.running() {
        return;
    }
    let result = target
        .validate()
        .map_err(|error| Error::new(E_FAIL, error))
        .and_then(|_| hook::Hook::install(hwnd, target.root()));
    match result {
        Ok(hook) if state.schedule.borrow_mut().start(Instant::now()) => {
            *state.hook.borrow_mut() = Some(hook);
            status(hwnd, crate::ui_text::text("long-capture-recording"));
        }
        Ok(_) => status(hwnd, crate::ui_text::text("long-capture-record-time-limit")),
        Err(error) => {
            let reason = crate::ui_text::format1(
                "long-capture-record-start-failed",
                "error",
                error.to_string(),
            );
            if input.modeless.get() {
                *input.error.borrow_mut() = Some(reason);
                return;
            }
            status(hwnd, &reason);
        }
    }
    controls(hwnd, input, false);
    drive(hwnd, input);
}
pub(super) unsafe fn command(hwnd: HWND, input: &Input) {
    if !input.recording.enabled() || input.finish.pending() {
        return;
    }
    if input.recording.running() {
        input.recording.stop();
        let busy = input.job.borrow().is_pending();
        controls(hwnd, input, busy);
        status(hwnd, crate::ui_text::text("long-capture-record-stopped"));
        drive(hwnd, input);
    } else {
        start(hwnd, input);
    }
}
pub(super) unsafe fn notify(hwnd: HWND, input: &Input, wp: WPARAM) {
    let wheel = input
        .recording
        .hook
        .borrow()
        .as_ref()
        .and_then(|hook| hook.take(wp));
    // Drain the hook's single queued notification even while another picker owns the desktop.
    if super::super::finish_route::suspended(hwnd) {
        return;
    }
    if let Some(wheel) = wheel {
        receive(hwnd, input, wheel);
    }
    // Do not indefinitely postpone the sole worker reply timer on fast wheels.
    if !input.job.borrow().is_pending() {
        drive(hwnd, input);
    }
}
unsafe fn receive(hwnd: HWND, input: &Input, wheel: hook::Wheel) {
    let state = &input.recording;
    if !state.running()
        || state.covered.get()
        || windows::Win32::System::SystemInformation::GetTickCount64().saturating_sub(wheel.time_ms)
            > 220
    {
        return;
    }
    let Some(target) = &state.target else {
        return;
    };
    match target.accepts_point(wheel.point) {
        Ok(true) => state.schedule.borrow_mut().notify(Instant::now()),
        Ok(false) => {}
        Err(error) => {
            state.stop();
            status(
                hwnd,
                &crate::ui_text::format1("long-capture-record-error", "error", error.to_string()),
            );
            controls(hwnd, input, input.job.borrow().is_pending());
        }
    }
}
pub(super) unsafe fn finish(hwnd: HWND, input: &Input) {
    input.recording.nav.clear();
    // Return the optional high-resolution lease before the composer reserves output.
    if let Some(map) = input.recording.minimap.borrow_mut().as_mut() {
        map.detail = None;
    }
    let pending = input
        .recording
        .hook
        .borrow()
        .as_ref()
        .and_then(|hook| hook.pending());
    if let Some(wheel) = pending {
        receive(hwnd, input, wheel);
    }
    input.recording.hook.borrow_mut().take();
    input.recording.preview_due.set(false);
    if input.recording.finalized() {
        super::finish::compose(hwnd, input);
        return;
    }
    input.recording.schedule.borrow_mut().finish(Instant::now());
    status(hwnd, crate::ui_text::text("long-capture-last-frame"));
    controls(hwnd, input, input.job.borrow().is_pending());
    drive(hwnd, input);
}
/// A handled reply must not also stop the drain or replace the recovery heading.
pub(super) unsafe fn completed(hwnd: HWND, input: &Input, completion: &Completion) -> bool {
    use crate::long_capture::Error::{FrameLimit, InputLimit, OutputLimit};
    let state = &input.recording;
    if state.nav.completed(hwnd, input, completion) {
        return true;
    }
    if !state.enabled() {
        return false;
    }
    match completion {
        Completion::SpatialAppend(Err(InputLimit | FrameLimit | OutputLimit))
            if state.has_panoramic() =>
        {
            // Admission is transactional. Never re-sample a full session or
            // treat an actual composition failure as a successful finish.
            if state.schedule.borrow().phase() == Phase::Draining {
                state.schedule.borrow_mut().discard_tail();
            } else {
                state.stop();
                status(hwnd, tr("long-capture-record-capacity"));
            }
            return true;
        }
        Completion::CaptureFailed(error)
            if error == long_capture_source::scroll::TARGET_COVERED
                && matches!(
                    state.schedule.borrow().phase(),
                    Phase::Recording | Phase::Draining
                ) =>
        {
            state.schedule.borrow_mut().covered(Instant::now());
            if state.running() && !state.covered.replace(true) {
                status(hwnd, crate::ui_text::text("long-capture-record-obscured"));
            }
            return true;
        }
        Completion::Append(Err(crate::long_capture::Error::ChangedEdges))
        | Completion::SpatialAppend(Err(crate::long_capture::Error::ChangedEdges))
        | Completion::Append(Ok(Append::Rejected(_)))
        | Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Rejected(_))) => {
            let edges = matches!(
                completion,
                Completion::Append(Err(_)) | Completion::SpatialAppend(Err(_))
            );
            let recovery = state.schedule.borrow_mut().unstable(Instant::now(), edges);
            let Some(recovery) = recovery else {
                return false;
            };
            let uncovered = state.covered.replace(false);
            let notice = match recovery {
                Recovery::Waiting => Some("long-capture-wait-overlap"),
                Recovery::Retrying if state.running() => Some("long-capture-retrying"),
                Recovery::Quiet if uncovered && state.running() => Some("long-capture-retrying"),
                Recovery::Quiet | Recovery::Retrying => None,
            };
            if let Some(id) = notice {
                state.recovering.set(true);
                status(hwnd, crate::ui_text::text(id));
            }
            return true;
        }
        Completion::Append(Ok(_)) | Completion::SpatialAppend(Ok(_)) => {
            let recovered = state.recovering.replace(false);
            if (state.covered.replace(false) || recovered) && state.running() {
                status(hwnd, crate::ui_text::text("long-capture-recording"));
            }
        }
        _ => {}
    }
    match completion {
        Completion::Append(Ok(Append::Added { .. }))
        | Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Added { .. })) => {
            state.preview_due.set(true);
            state.schedule.borrow_mut().completed(Instant::now());
            if let Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Added {
                x,
                y,
            })) = completion
            {
                if state.running() && !input.finish.pending() && state.advance_viewport(*x, *y) {
                    // Release the map borrow before entering synchronous Win32 paint.
                    overlay::refresh(hwnd);
                }
            }
        }
        Completion::Append(Ok(Append::Duplicate))
        | Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Duplicate)) => {
            state.schedule.borrow_mut().completed(Instant::now());
        }
        Completion::Preview(Err(crate::long_capture::Error::UnconfirmedEdges)) => {}
        Completion::Compose(Ok(_)) | Completion::SpatialCompose(Ok(_)) => state.cancel(),
        Completion::PanoramicPreview(Ok(mm))
            if mm.exposure.active_pending > 0 && state.nav.observing_axis().is_none() =>
        {
            state.schedule.borrow_mut().observe_gap(Instant::now())
        }
        Completion::Prepared(_)
        | Completion::Preview(Ok(_))
        | Completion::SpatialPreview(Ok(_))
        | Completion::PanoramicPreview(_) => {}
        _ => state.stop(),
    }
    false
}
pub(super) unsafe fn drive(hwnd: HWND, input: &Input) {
    drive_with_timer(hwnd, input, |delay| {
        SetTimer(Some(hwnd), TIMER, delay, None) != 0
    });
}
pub(super) unsafe fn request_detail(hwnd: HWND, input: &Input) {
    input.recording.preview_due.set(true);
    if !input.job.borrow().is_pending() {
        drive(hwnd, input);
    }
}
unsafe fn drive_with_timer(hwnd: HWND, input: &Input, arm: impl FnOnce(u32) -> bool) {
    // The UI owns one desired snapshot. Merge clicks while a sample is in
    // flight, then commit the whole snapshot before movement or final drain.
    if !input.job.borrow().is_pending() && input.recording.has_panoramic() {
        let prefs = input.recording.panoramic_prefs();
        let changed = input.job.borrow().snapshot().panoramic.is_some_and(|s| {
            // A settled animation can change the mosaic even on Duplicate.
            if input.recording.refinements.replace(s.refinements) != s.refinements {
                input.recording.preview_due.set(true);
            }
            s.crop_mode != prefs.crop_mode
        });
        if changed {
            let result = input.job.borrow_mut().set_crop_mode(prefs.crop_mode);
            if result.is_err() {
                ui::abort_error(
                    hwnd,
                    input,
                    "long-capture-failed",
                    tr("long-capture-worker-stopped"),
                );
                return;
            }
            // A slider release coalesced behind this preference change still
            // needs a preview at the new dimensions.
            if !input.recording.nav.zoom.changed() {
                input.recording.preview_due.set(false);
            }
            waiting(hwnd, input);
        }
    }
    if !input.recording.enabled() {
        return;
    }
    movement::drive(hwnd, input);
    if input.recording.has_panoramic()
        && !input.finish.pending()
        && !input.job.borrow().is_pending()
        && input.recording.preview_due.replace(false)
    {
        let zoom = &input.recording.nav.zoom;
        let queued = input.job.borrow_mut().preview_zoom(zoom.request());
        if queued.is_ok() {
            waiting(hwnd, input);
        } else {
            status(hwnd, tr("long-capture-auto-preview-failed"));
        }
    }
    if input.recording.has_panoramic() {
        overlay::navigation::drive(hwnd, input);
    }
    let busy = input.job.borrow().is_pending();
    let action = input
        .recording
        .schedule
        .borrow_mut()
        .action(Instant::now(), busy);
    match action {
        Action::Capture => {
            let result = match input.recording.nav.observing_axis() {
                Some(axis) => input.job.borrow_mut().observe_navigation(axis),
                None => input.job.borrow_mut().capture(),
            };
            if result.is_ok() {
                waiting(hwnd, input);
            } else {
                input.recording.stop();
                input.finish.retry();
                status(hwnd, crate::ui_text::text("long-capture-sample-failed"));
            }
        }
        // One finish request commits only accepted pixels, even if the bounded
        // tail resample failed. The composer handles an unconfirmed first pair.
        Action::Compose => super::finish::compose(hwnd, input),
        Action::Limit => {
            input.recording.stop();
            input.finish.retry();
            status(hwnd, crate::ui_text::text("long-capture-record-time-limit"));
            controls(hwnd, input, false);
        }
        Action::Idle => {
            let can_preview = input.job.borrow().snapshot().confirmed_edges.is_some()
                || input.job.borrow().snapshot().frame_count == 1
                || input.job.borrow().snapshot().spatial_position.is_some()
                || input.job.borrow().snapshot().panoramic.is_some();
            if !busy
                && !input.finish.pending()
                && input.recording.preview_due.get()
                && can_preview
                && !input.recording.schedule.borrow().needs_timer(false)
            {
                input.recording.preview_due.set(false);
                let result = input.job.borrow_mut().preview();
                if result.is_ok() {
                    waiting(hwnd, input);
                }
            }
        }
    }
    let busy = input.job.borrow().is_pending();
    let delay = input
        .recording
        .schedule
        .borrow()
        .wake_after(Instant::now(), busy);
    if let Some(delay) = delay {
        if !arm(delay.as_millis().clamp(1, 300_000) as u32) {
            // The timer is also the sole background-reply wakeup; merely stopping recording leaves in-flight tasks and disabled controls.
            *input.error.borrow_mut() =
                Some(crate::ui_text::text("long-capture-wait-failed").into());
            close(hwnd, input);
        }
    } else {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
}
pub(super) unsafe fn update_control(hwnd: HWND, input: &Input, busy: bool) {
    let state = &input.recording;
    if let Ok(control) = GetDlgItem(Some(hwnd), 112) {
        let _ = ShowWindow(control, if state.enabled() { SW_SHOW } else { SW_HIDE });
        let _ = EnableWindow(
            control,
            state.enabled() && !input.finish.pending() && (state.running() || !busy),
        );
    }
    let _ = SetDlgItemTextW(
        hwnd,
        112,
        &HSTRING::from(if state.running() {
            crate::ui_text::text("long-capture-record-stop")
        } else {
            crate::ui_text::text("long-capture-record-resume")
        }),
    );
}
pub(super) const MESSAGE: u32 = hook::MESSAGE;

#[cfg(test)]
#[path = "long_capture_recording_runtime_tests.rs"]
mod runtime_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_recording_tests.rs"]
mod tests;
