//! Publication is a transaction tied to the document, authority and clipboard
//! sequence, not keyboard focus. Only pre-mutation lock contention is resumable.
use super::*;
use crate::desktop::clipboard::{Attempt, PreparedFormats};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
pub(super) struct Pending {
    pub ready: Ready,
    pub paths: Vec<PathBuf>,
    pub staging: Option<PreparedFormats>,
    until: Instant,
    attempts: u8,
}
impl Pending {
    fn new(mut ready: Ready, job: &Job) -> Result<Self, String> {
        let paths = ready
            .cache
            .take()
            .map(|c| c.commit(&job.cancel))
            .transpose()
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
        Ok(Self {
            ready,
            paths,
            staging: None,
            until: Instant::now() + Duration::from_millis(400),
            attempts: 0,
        })
    }
}
fn collectible(job: &Job) -> bool {
    job.pending.is_some()
        || job.ready_to_join.load(Ordering::Acquire)
        || job.worker.as_ref().is_some_and(JoinHandle::is_finished)
}
pub(super) unsafe fn poll(
    hwnd: HWND,
    state: &State,
    current_sequence: impl FnOnce() -> u32,
    publish: impl FnOnce(HWND, &mut Pending, Option<u32>) -> windows::core::Result<Attempt>,
) {
    if !state.copy_job.borrow().as_ref().is_some_and(collectible) {
        return;
    }
    let mut job = state.copy_job.borrow_mut().take().unwrap();
    let _ = KillTimer(Some(hwnd), TIMER);
    let result = job.worker.take().map(|w| {
        w.join()
            .unwrap_or_else(|_| Err("Copy worker failed".into()))
    });
    drop(job.permit.take());
    if let Some(next) = job.next.take() {
        drop(result);
        // Release retained HGLOBALs and old file stages before starting another job.
        drop(job);
        if IsWindow(Some(hwnd)).as_bool()
            && !state.modals.blocked()
            && !next.cancel.load(Ordering::Acquire)
            && !next.sequence.is_some_and(|s| current_sequence() != s)
            && state.inline_text.borrow().is_none()
            && (next
                .plan
                .as_ref()
                .is_none_or(|plan| plan.original.is_none())
                || crate::desktop::pin_anim_extract::untouched(state).is_some())
            && next.stamp.matches(
                &state.canvas.borrow(),
                state.resolved_display.borrow().as_ref(),
            )
        {
            start_guarded_at(hwnd, state, next.plan, next.sequence, next.origin);
        }
        return;
    }
    if !IsWindow(Some(hwnd)).as_bool()
        || (job.original && crate::desktop::pin_anim_extract::untouched(state).is_none())
        || state.inline_text.borrow().is_some()
        || job.sequence.is_some_and(|s| current_sequence() != s)
        || !eligible(
            &state.canvas.borrow(),
            state.resolved_display.borrow().as_ref(),
            &job,
        )
    {
        return;
    }
    let mut p = match job.pending.take() {
        Some(p) if Instant::now() >= p.until => {
            report(hwnd, crate::ui_text::text("action-copy-unavailable"));
            return;
        }
        Some(p) => p,
        None => match result
            .expect("copy missing encoder and pending payload")
            .and_then(|r| r.map(|r| Pending::new(r, &job)).transpose())
        {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(e) => {
                report(hwnd, &e);
                return;
            }
        },
    };
    match publish(hwnd, &mut p, job.sequence) {
        Ok(Attempt::Busy(error)) => {
            p.attempts += 1;
            if p.attempts >= 8 || Instant::now() >= p.until {
                report(hwnd, &error.to_string());
            } else if SetTimer(Some(hwnd), TIMER, 50, None) == 0 {
                report(hwnd, crate::ui_text::text("action-copy-unavailable"));
            } else {
                job.pending = Some(p);
                *state.copy_job.borrow_mut() = Some(job);
            }
        }
        Ok(Attempt::Finished(Some(sequence))) => {
            if let Some(content) = p.ready.editable.as_mut().and_then(Arc::get_mut) {
                content.origin = job.origin.clone();
            }
            crate::desktop::export_image_autosave::copied(
                state,
                job.stamp.clone(),
                p.ready.payload.png.clone(),
            );
            state.editable_clipboard.borrow_mut().published_at(
                sequence,
                if job.preserve_edits {
                    p.ready.editable
                } else {
                    None
                },
                job.origin.take(),
            );
            // Only explicit, sequence-guarded pin copies get a receipt. A
            // notification failure cannot turn a committed copy into a retry.
            if job.close_after_confirmation && job.sequence.is_some() {
                crate::desktop::pin_window::dblclick::copy_confirmed(hwnd, state);
            } else if job.sequence.is_some()
                && state.lifetime.owns(hwnd)
                && state.canvas.borrow().pinned
            {
                if let Err(e) = crate::desktop::extension_notices::copied_image(hwnd, state) {
                    eprintln!("native-copy-notice: {}", e.code());
                }
            }
        }
        Ok(Attempt::Finished(None)) => {}
        Err(error) => report(hwnd, &error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completion_wake_is_actionable_before_the_worker_thread_exits() {
        let state = State::new(None, false).unwrap();
        let (release, wait) = std::sync::mpsc::channel();
        let (returned, rx) = std::sync::mpsc::channel();
        install_gated(&state, wait, returned);
        {
            let jobs = state.copy_job.borrow();
            let job = jobs.as_ref().unwrap();
            assert!(!collectible(job));
            job.ready_to_join.store(true, Ordering::Release);
            assert!(!job.worker.as_ref().unwrap().is_finished());
            assert!(collectible(job));
        }
        release.send(()).unwrap();
        assert!(!rx.recv().unwrap());
    }
}
