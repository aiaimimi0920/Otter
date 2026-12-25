//! Freeze a review only for a destructive edit or output. Do not carry HWNDs, UI borrows or
//! mutable document state onto workers. Native file pickers and print preview stay on the UI thread.
use super::*;
use crate::desktop::popup_frozen_worker::{Job, Slot};
use std::sync::atomic::{AtomicBool, Ordering};

enum Completion {
    Redacted(SopStep),
    NoMatch,
    Output(export::Prepared),
}
pub(super) struct Work {
    job: Job<Result<Completion>>,
    redacting: bool,
    reviewed: bool,
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) fn worker_finished() -> bool {
    read(|s| s.work.as_ref().is_some_and(|w| w.job.is_finished())) == Some(true)
}
pub(super) unsafe fn cancel(hwnd: HWND) {
    update(|s| {
        if let Some(work) = &s.work {
            work.job.cancel.store(true, Ordering::Release);
            s.status = Some("sop-review-cancelling");
        }
    });
    redraw(hwnd);
}

unsafe fn timer(hwnd: HWND, on: bool) -> bool {
    if read(|s| s.timer) == Some(on) {
        return true;
    }
    if on {
        if SetTimer(Some(hwnd), TIMER, 40, None) == 0 {
            return false;
        }
    } else {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    update(|s| s.timer = on);
    true
}
pub(super) unsafe fn refresh(hwnd: HWND) {
    let pending = update(|s| {
        if s.work.is_some() {
            return true;
        }
        let rows = s.layout.visible(s.doc.steps.len(), s.scroll);
        s.preview.update(&s.temp_dir, &s.doc, s.selected, rows)
    });
    if let Some(on) = pending {
        if !timer(hwnd, on) {
            update(|s| {
                s.preview.invalidate();
                s.status = Some("sop-review-load-failed");
            });
        }
        redraw(hwnd);
    }
}

unsafe fn error(hwnd: HWND, redacting: bool) {
    let key = if redacting {
        "sop-redact-failed"
    } else {
        "sop-export-failed"
    };
    update(|s| {
        s.status = Some("sop-review-failed");
        s.modal = true;
    });
    export::warn(hwnd, key);
    update(|s| s.modal = false);
    redraw(hwnd);
}
unsafe fn launch(
    hwnd: HWND,
    redacting: bool,
    reviewed: bool,
    run: impl FnOnce(&AtomicBool) -> Result<Completion> + Send + 'static,
) {
    if !timer(hwnd, true) {
        error(hwnd, redacting);
        return;
    }
    let job = Slot::default().start_output("otter-tutorial-output", run);
    let Ok(job) = job else {
        error(hwnd, redacting);
        return;
    };
    update(|s| {
        s.work = Some(Work {
            job,
            redacting,
            reviewed,
        });
        s.status = Some(if redacting {
            "sop-review-redacting"
        } else {
            "sop-review-exporting"
        });
        s.hover = None;
        s.mask = false;
        if redacting {
            s.preview.invalidate();
            s.painter = None;
            s.pending_pin = None;
        }
    });
    fields::sync(false);
    redraw(hwnd);
}

pub(super) unsafe fn redact(hwnd: HWND, area: Option<SopRect>) {
    let key = if area.is_some() {
        "sop-review-mask-confirm"
    } else {
        "sop-review-redact-confirm"
    };
    if !confirm(hwnd, key) {
        return;
    }
    apply_mask(hwnd, area);
}
pub(super) unsafe fn apply_mask(hwnd: HWND, area: Option<SopRect>) {
    let Some((mut step, dir)) = read(|s| Some((s.step()?.clone(), s.temp_dir.clone()))).flatten()
    else {
        return;
    };
    launch(hwnd, true, false, move |cancel| {
        let _apt = crate::desktop::Apartment::new()?;
        if let Some(rect) = area {
            export::redact_area(&dir, &mut step, rect, cancel)?;
        } else if !export::auto_redact_step(&dir, &mut step, cancel)? {
            return Ok(Completion::NoMatch);
        }
        Ok(Completion::Redacted(step))
    });
}

pub(super) unsafe fn export(hwnd: HWND, a: Action) {
    update(|s| s.modal = true);
    let choice = export::choose(hwnd, a);
    if update(|s| {
        s.modal = false;
        s.hwnd
    }) != Some(hwnd)
    {
        return;
    }
    let destination = match choice {
        Ok(Some(d)) => d,
        Ok(None) => {
            update(|s| s.status = Some("sop-review-cancelled"));
            redraw(hwnd);
            return;
        }
        Err(_) => {
            error(hwnd, false);
            return;
        }
    };
    let reviewed = read(|s| s.policy.get().force_redaction) == Some(true);
    if reviewed && !confirm(hwnd, "sop-review-policy-confirm") {
        return;
    }
    publish(hwnd, destination, reviewed);
}
pub(super) unsafe fn publish(hwnd: HWND, destination: export::Destination, reviewed: bool) {
    let Some((doc, dir)) = read(|s| {
        (!s.busy() && (reviewed || !s.policy.get().force_redaction))
            .then(|| (s.doc.clone(), s.temp_dir.clone()))
    })
    .flatten() else {
        return;
    };
    launch(hwnd, false, reviewed, move |cancel| {
        export::generate(destination, &doc, &dir, cancel).map(Completion::Output)
    });
}

pub(super) unsafe fn tick(hwnd: HWND) {
    let done = update(|s| {
        let work = s.work.as_mut()?;
        if !work.reviewed && !work.redacting && s.policy.get().force_redaction {
            work.job.cancel.store(true, Ordering::Release);
        }
        let result = work.job.poll()?;
        let redacting = work.redacting;
        let cancel = work.job.cancel.clone();
        let reviewed = work.reviewed;
        s.work = None;
        Some((redacting, reviewed, cancel, result))
    })
    .flatten();
    if let Some((redacting, reviewed, cancel, result)) = done {
        // A last-moment cancellation must not undo a completed file commit or restore cleartext.
        let mut reset = false;
        let key = match result {
            Ok(Ok(Completion::Redacted(step))) => {
                update(|s| {
                    s.doc.steps[s.selected] = step;
                    s.history = Default::default();
                });
                reset = true;
                "sop-review-redacted"
            }
            Ok(Ok(Completion::NoMatch)) => "sop-review-not-found",
            Ok(Ok(Completion::Output(_))) if cancel.load(Ordering::Acquire) => {
                "sop-review-cancelled"
            }
            Ok(Ok(Completion::Output(export::Prepared::File(file)))) => {
                // No message pump runs between the policy check in this tick and the final rename.
                if file.commit(&cancel).is_ok() {
                    update(|s| {
                        s.history.exported = true;
                        s.history.editing = None;
                    });
                    "sop-review-saved"
                } else {
                    error(hwnd, false);
                    "sop-review-failed"
                }
            }
            Ok(Ok(Completion::Output(export::Prepared::Print(img)))) => {
                update(|s| s.modal = true);
                let result = export::print(hwnd, img, || {
                    read(|s| s.hwnd == hwnd && (reviewed || !s.policy.get().force_redaction))
                        == Some(true)
                });
                if update(|s| {
                    s.modal = false;
                    s.hwnd
                }) != Some(hwnd)
                {
                    return;
                }
                if result.is_err() {
                    error(hwnd, false);
                    "sop-review-failed"
                } else {
                    "sop-review-print-closed"
                }
            }
            Ok(Err(e)) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
                "sop-review-cancelled"
            }
            _ => {
                error(hwnd, redacting);
                "sop-review-failed"
            }
        };
        update(|s| s.status = Some(key));
        fields::sync(reset);
    }
    if read(|s| s.work.is_none() && !s.modal) == Some(true) {
        refresh(hwnd);
    }
}
