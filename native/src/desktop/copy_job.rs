//! Single-task image preparation for explicit copy commands; cancellation/document changes prohibit late results from overwriting the system clipboard.
use super::{canvas::Canvas, State};
use crate::desktop::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{w, HSTRING};

pub(super) const TIMER: usize = 0x4F5C;
pub(super) const COMMAND: usize = 0x1040;
pub(super) const COMMAND_BEAUTIFIED: usize = 0x21f9;
pub(super) type Authority = std::rc::Rc<std::cell::RefCell<Arc<AtomicBool>>>;
#[cfg(test)]
#[path = "copy_contention_tests.rs"]
pub(super) mod contention_tests;
#[path = "copy_file_plan.rs"]
mod file_plan;
#[path = "copy_publication.rs"]
mod publication;
type Output = Result<Option<Ready>, String>;
struct Ready {
    payload: super::clipboard_bitmap::Payload,
    cache: Option<crate::clipboard_cache::Prepared>,
    editable: Option<Arc<super::clipboard_editable::Content>>,
}
pub(super) struct Job {
    zoom: Option<super::export::zoom::Request>,
    beautify: Option<super::export::source_resolution::beautify::Settings>,
    ready_to_join: Arc<AtomicBool>,
    pending: Option<publication::Pending>,
    permit: Option<crate::edit_worker_budget::Permit<'static>>,
    worker: Option<JoinHandle<Output>>,
    cancel: Arc<AtomicBool>,
    stamp: super::display_snapshot::Stamp,
    sequence: Option<u32>,
    preserve_edits: bool,
    close_after_confirmation: bool,
    original: bool,
    origin: Option<super::clipboard_placement::Origin>,
    next: Option<Next>,
}
impl Job {
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(next) = &self.next {
            next.cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

#[cfg(test)]
pub(super) fn install_gated(
    state: &State,
    release: std::sync::mpsc::Receiver<()>,
    returned: std::sync::mpsc::Sender<bool>,
) {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    *state.copy_job.borrow_mut() = Some(Job {
        zoom: None,
        beautify: None,
        ready_to_join: Default::default(),
        pending: None,
        permit: Some(crate::edit_worker_budget::Permit::acquire_output().unwrap()),
        worker: Some(otter_core::unwind::spawn_typed_unnamed(move || {
            let _ = release.recv_timeout(std::time::Duration::from_secs(5));
            returned
                .send(worker_cancel.load(Ordering::Acquire))
                .unwrap();
            Ok(None)
        })),
        cancel,
        stamp: super::display_snapshot::Stamp::capture(&state.canvas.borrow(), None),
        sequence: None,
        preserve_edits: false,
        close_after_confirmation: false,
        original: false,
        origin: None,
        next: None,
    });
}
// New explicit copy requests occupy at most one successor slot; reclaim old encoders first, without key-callback joins or parallel encoding.
struct Next {
    stamp: super::display_snapshot::Stamp,
    plan: Option<file_plan::Plan>,
    sequence: Option<u32>,
    origin: Option<super::clipboard_placement::Origin>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
fn prepare(
    canvas: &Canvas,
    frame: Option<&super::display_frame::Frame>,
) -> Result<Option<Job>, String> {
    prepare_with_plan(None, canvas, frame, None)
}
fn prepare_with_plan(
    wake_hwnd: Option<isize>,
    canvas: &Canvas,
    frame: Option<&super::display_frame::Frame>,
    plan: Option<file_plan::Plan>,
) -> Result<Option<Job>, String> {
    let Some((image, editor)) = super::display_snapshot::capture(canvas, frame) else {
        return Ok(None);
    };
    let permit = crate::edit_worker_budget::Permit::acquire_output()
        .ok_or("Native output worker limit reached")?;
    let stamp = super::display_snapshot::Stamp::capture(canvas, frame);
    let opacity = canvas.normal_opacity;
    let mut style = super::export::style::Snapshot::capture_output(canvas, frame);
    if plan.as_ref().is_some_and(|p| p.original.is_some()) {
        style.translation = None;
    }
    let zoom = plan.as_ref().and_then(|p| p.zoom);
    let beautify = plan.as_ref().and_then(|p| p.beautify);
    style.zoom = zoom;
    style.beautify = beautify;
    let preserve_edits = zoom.is_none()
        && beautify.is_none()
        && style.translation.is_none()
        && canvas.minified.is_none()
        && plan.as_ref().is_none_or(|plan| plan.original.is_none());
    let original = plan.as_ref().is_some_and(|plan| plan.original.is_some());
    // Resolved pixels belong to their display source, not this canvas's old capture.
    let capture_source = (preserve_edits && frame.is_none())
        .then(|| canvas.capture_source().cloned())
        .flatten();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let ready_to_join = Arc::new(AtomicBool::new(false));
    let prepared = ready_to_join.clone();
    #[cfg(test)]
    let gate = contention_tests::receipt_tests::take_encoder_gate();
    let worker = spawn_typed("otter-copy", move || {
        let outcome = (|| -> Output {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.wait()?;
            }
            if signal.load(Ordering::Acquire) {
                return Ok(None);
            }
            let frame_style = style.style;
            let result = style
                .clipboard_cancellable(&image, &editor, opacity, &signal)
                .map_err(|error| error.to_string());
            if signal.load(Ordering::Acquire) {
                Ok(None)
            } else {
                let payload = result?;
                let cache = plan
                    .map(|plan| plan.stage(payload.png.clone(), &signal))
                    .transpose()?;
                if signal.load(Ordering::Acquire) {
                    Ok(None)
                } else {
                    let editable = preserve_edits.then(|| {
                        Arc::new(super::clipboard_editable::Content {
                            image,
                            editor,
                            opacity,
                            frame_style,
                            capture_source,
                            origin: None,
                        })
                    });
                    Ok(Some(Ready {
                        payload,
                        cache,
                        editable,
                    }))
                }
            }
        })();
        // Nothing that can wait for the UI may follow this release. The
        // posted wake is actionable even before JoinHandle::is_finished.
        prepared.store(true, Ordering::Release);
        if !signal.load(Ordering::Acquire) {
            if let Some(raw) = wake_hwnd {
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(raw as *mut _)),
                        WM_TIMER,
                        WPARAM(TIMER),
                        LPARAM(0),
                    )
                };
            }
        }
        outcome
    })
    .map_err(|error| error.to_string())?;
    Ok(Some(Job {
        zoom,
        beautify,
        ready_to_join,
        pending: None,
        permit: Some(permit),
        worker: Some(worker),
        cancel,
        stamp,
        sequence: None,
        preserve_edits,
        close_after_confirmation: false,
        original,
        origin: None,
        next: None,
    }))
}
fn eligible(canvas: &Canvas, frame: Option<&super::display_frame::Frame>, job: &Job) -> bool {
    !job.cancel.load(Ordering::Acquire) && job.stamp.matches(canvas, frame)
}
pub(super) unsafe fn start(hwnd: HWND, state: &State) {
    start_kind(hwnd, state, false, false);
}
pub(super) unsafe fn start_beautified(hwnd: HWND, state: &State) {
    if state.modals.blocked()
        || state.file_dialog.get()
        || (state.resolved_display.borrow().is_none() && state.canvas.borrow().image.is_none())
    {
        return;
    }
    super::extension_notices::clear_image_receipt(state);
    match file_plan::Plan::from_state(state) {
        Ok(mut plan) => {
            plan.beautify = Some(state.appearance.active_beautify_settings());
            let sequence = windows::Win32::System::DataExchange::GetClipboardSequenceNumber();
            start_guarded(hwnd, state, Some(plan), Some(sequence));
        }
        Err(error) => report(hwnd, &error),
    }
}
pub(super) unsafe fn start_close_on_confirmation(hwnd: HWND, state: &State) {
    if state.copy_job.borrow().is_some() {
        return;
    }
    start_kind(hwnd, state, true, true);
}
pub(super) unsafe fn start_static_frame(hwnd: HWND, state: &State) {
    start_kind(hwnd, state, true, false);
}
pub(super) unsafe fn start_scaled(
    hwnd: HWND,
    state: &State,
    request: super::export::zoom::Request,
) {
    match file_plan::Plan::from_state(state) {
        Ok(mut plan) => {
            plan.zoom = Some(request);
            let sequence = windows::Win32::System::DataExchange::GetClipboardSequenceNumber();
            start_guarded(hwnd, state, Some(plan), Some(sequence));
        }
        Err(error) => report(hwnd, &error),
    }
}
unsafe fn start_kind(hwnd: HWND, state: &State, static_frame: bool, close_on_confirmation: bool) {
    if state.modals.blocked()
        || state.file_dialog.get()
        || (state.resolved_display.borrow().is_none() && state.canvas.borrow().image.is_none())
    {
        return;
    }
    super::extension_notices::clear_image_receipt(state);
    #[cfg(test)]
    if contention_tests::start_private(hwnd, state, static_frame, close_on_confirmation) {
        return;
    }
    let sequence = windows::Win32::System::DataExchange::GetClipboardSequenceNumber();
    match file_plan::Plan::from_state(state) {
        Ok(mut plan) => {
            if !static_frame {
                plan.original = super::pin_anim_extract::untouched(state);
            }
            let origin = super::clipboard_placement::Origin::capture(hwnd, state);
            start_guarded_with_intent(
                hwnd,
                state,
                Some(plan),
                Some(sequence),
                origin,
                close_on_confirmation,
            );
        }
        Err(error) => report(hwnd, &error),
    }
}
pub(super) unsafe fn start_with_plan(hwnd: HWND, state: &State, plan: Option<file_plan::Plan>) {
    start_guarded(hwnd, state, plan, None);
}
unsafe fn start_guarded(
    hwnd: HWND,
    state: &State,
    plan: Option<file_plan::Plan>,
    sequence: Option<u32>,
) {
    // Sample before preparing pixels/starting workers, matching the pointer timing of the baseline copy entry.
    let origin = super::clipboard_placement::Origin::capture(hwnd, state);
    start_guarded_at(hwnd, state, plan, sequence, origin);
}
pub(super) unsafe fn start_guarded_at(
    hwnd: HWND,
    state: &State,
    plan: Option<file_plan::Plan>,
    sequence: Option<u32>,
    origin: Option<super::clipboard_placement::Origin>,
) {
    start_guarded_with_intent(hwnd, state, plan, sequence, origin, false);
}
unsafe fn start_guarded_with_intent(
    hwnd: HWND,
    state: &State,
    plan: Option<file_plan::Plan>,
    sequence: Option<u32>,
    origin: Option<super::clipboard_placement::Origin>,
    close_on_confirmation: bool,
) {
    if state.file_dialog.get() {
        return;
    }
    if !super::display_snapshot::ready(state) {
        cancel(state);
        return;
    }
    if let Some(job) = state.copy_job.borrow_mut().as_mut() {
        if close_on_confirmation {
            return;
        }
        if state.anim_pin.borrow().is_none()
            && job.zoom == plan.as_ref().and_then(|p| p.zoom)
            && job.beautify == plan.as_ref().and_then(|p| p.beautify)
            && job.sequence == sequence
            && eligible(
                &state.canvas.borrow(),
                state.resolved_display.borrow().as_ref(),
                job,
            )
        {
            job.origin = origin;
            job.close_after_confirmation = false;
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        state
            .copy_authority
            .replace(cancel.clone())
            .store(true, Ordering::Release);
        job.cancel.store(true, Ordering::Release);
        job.next = Some(Next {
            stamp: super::display_snapshot::Stamp::capture(
                &state.canvas.borrow(),
                state.resolved_display.borrow().as_ref(),
            ),
            plan,
            sequence,
            origin,
            cancel,
        });
        return;
    }
    if SetTimer(Some(hwnd), TIMER, 50, None) == 0 {
        report(hwnd, crate::ui_text::text("action-copy-unavailable"));
        return;
    }
    let prepared = prepare_with_plan(
        Some(hwnd.0 as isize),
        &state.canvas.borrow(),
        state.resolved_display.borrow().as_ref(),
        plan,
    );
    match prepared {
        Ok(mut job) => {
            if let Some(job) = &mut job {
                job.sequence = sequence;
                job.preserve_edits &= !state.is_art();
                job.origin = origin;
                job.close_after_confirmation = close_on_confirmation;
                // Cancel old workers across windows; original windows still reclaim old results, without HWND/State transfer.
                state
                    .copy_authority
                    .replace(job.cancel.clone())
                    .store(true, Ordering::Release);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
            *state.copy_job.borrow_mut() = job;
        }
        Err(error) => {
            let _ = KillTimer(Some(hwnd), TIMER);
            report(hwnd, &error);
        }
    }
}
pub(super) fn cancel(state: &State) {
    if let Some(job) = state.copy_job.borrow().as_ref() {
        job.cancel();
    }
}
pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    #[cfg(test)]
    if contention_tests::poll_private(hwnd, state) {
        return;
    }
    publication::poll(
        hwnd,
        state,
        || windows::Win32::System::DataExchange::GetClipboardSequenceNumber(),
        |owner, p, sequence| {
            super::clipboard::copy_formats_checked(
                owner,
                &p.ready.payload,
                &p.paths,
                sequence,
                &mut p.staging,
            )
        },
    );
}

// Tests replace only the final external side effect; reclamation, cancellation, and document validation fully share production paths.
pub(super) unsafe fn poll_using(
    hwnd: HWND,
    state: &State,
    publish: impl FnOnce(HWND, &super::clipboard_bitmap::Payload) -> windows::core::Result<()>,
) {
    poll_files_using(hwnd, state, |owner, payload, _| publish(owner, payload));
}

unsafe fn poll_files_using(
    hwnd: HWND,
    state: &State,
    publish: impl FnOnce(
        HWND,
        &super::clipboard_bitmap::Payload,
        &[std::path::PathBuf],
    ) -> windows::core::Result<()>,
) {
    poll_guarded(
        hwnd,
        state,
        || 0,
        |owner, payload, paths, _| publish(owner, payload, paths).map(|()| None),
    );
}
unsafe fn poll_guarded(
    hwnd: HWND,
    state: &State,
    current_sequence: impl FnOnce() -> u32,
    publish: impl FnOnce(
        HWND,
        &super::clipboard_bitmap::Payload,
        &[std::path::PathBuf],
        Option<u32>,
    ) -> windows::core::Result<Option<u32>>,
) {
    publication::poll(hwnd, state, current_sequence, |owner, p, expected| {
        publish(owner, &p.ready.payload, &p.paths, expected)
            .map(super::clipboard::Attempt::Finished)
    });
}
unsafe fn report(hwnd: HWND, message: &str) {
    crate::desktop::modal_message::show(
        Some(hwnd),
        &HSTRING::from(crate::ui_text::format(
            "action-copy-failed",
            &[("error", message.into())],
        )),
        w!("Otter"),
        MB_OK | MB_ICONWARNING,
    );
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "copy_file_tests.rs"]
mod file_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "copy_job_tests.rs"]
mod tests;
