//! Freeze a review only for output. Do not carry HWNDs, UI borrows or
//! mutable document state onto workers. Native file pickers and print preview stay on the UI thread.
use super::*;
use crate::desktop::popup_frozen_worker::{Job, Slot};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::ERROR_CANCELLED;

pub(super) struct Work {
    job: Job<Result<export::Prepared>>,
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
        if s.reader.is_some() {
            return false;
        }
        let rows = s.layout.visible(s.doc.steps.len(), s.scroll);
        s.preview.update(&s.temp_dir, &s.doc, s.selected, rows) || s.transfer.pending()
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

unsafe fn error(hwnd: HWND) {
    update(|s| {
        s.status = Some("sop-review-failed");
        s.modal = true;
    });
    export::warn(hwnd, "sop-export-failed");
    update(|s| s.modal = false);
    redraw(hwnd);
}
unsafe fn launch(
    hwnd: HWND,
    run: impl FnOnce(&AtomicBool) -> Result<export::Prepared> + Send + 'static,
) {
    if !timer(hwnd, true) {
        error(hwnd);
        return;
    }
    let job = Slot::default().start_output("otter-tutorial-output", run);
    let Ok(job) = job else {
        error(hwnd);
        return;
    };
    update(|s| {
        s.work = Some(Work { job });
        s.status = Some("sop-review-exporting");
        s.hover = None;
        s.mask = false;
    });
    fields::sync(false);
    redraw(hwnd);
}

pub(super) unsafe fn preview(hwnd: HWND, a: Action) {
    let Some((doc, dir)) = read(|s| (s.doc.clone(), s.temp_dir.clone())) else {
        return;
    };
    launch(hwnd, move |cancel| {
        export::compose_png(a, &doc, &dir, cancel).map(|img| export::Prepared::Preview(a, img))
    });
    update(|s| {
        if s.work.is_some() {
            s.status = Some("sop-preview-wait")
        }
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
            error(hwnd);
            return;
        }
    };
    publish(hwnd, destination);
}
pub(super) unsafe fn publish(hwnd: HWND, destination: export::Destination) {
    if read(|s| s.reader.is_some()) == Some(true) {
        let Some(img) = read(|s| {
            let view = s.reader.as_ref()?;
            (!s.transfer.pending()
                && !s.modal
                && s.work.is_none()
                && matches!(
                    (&destination, view.action),
                    (export::Destination::Png(_), Action::ExportLongPng)
                        | (export::Destination::Inline(_), Action::ExportInlinePng)
                ))
            .then(|| view.image.clone())
        })
        .flatten() else {
            redraw(hwnd);
            return;
        };
        if let export::Destination::Png(path) | export::Destination::Inline(path) = destination {
            launch(hwnd, move |cancel| export::save_png(&path, &img, cancel));
        }
        return;
    }
    let Some((doc, dir)) =
        read(|s| (!s.busy()).then(|| (s.doc.clone(), s.temp_dir.clone()))).flatten()
    else {
        return;
    };
    launch(hwnd, move |cancel| {
        export::generate(destination, &doc, &dir, cancel)
    });
}

pub(super) unsafe fn tick(hwnd: HWND) {
    transfer::poll(hwnd);
    let done = update(|s| {
        let work = s.work.as_mut()?;
        let result = work.job.poll()?;
        let cancel = work.job.cancel.clone();
        s.work = None;
        Some((cancel, result))
    })
    .flatten();
    if let Some((cancel, result)) = done {
        let key = match result {
            _ if cancel.load(Ordering::Acquire) => "sop-review-cancelled",
            Ok(Ok(export::Prepared::Preview(action, image))) => {
                reader::show(hwnd, action, image);
                "sop-preview-hint"
            }
            Ok(Ok(export::Prepared::File(file))) => {
                if file.commit(&cancel).is_ok() {
                    update(|s| {
                        s.history.exported = true;
                        s.history.editing = None;
                    });
                    "sop-review-saved"
                } else {
                    error(hwnd);
                    "sop-review-failed"
                }
            }
            Ok(Ok(export::Prepared::Print(img))) => {
                update(|s| s.modal = true);
                let result = export::print(hwnd, img, || read(|s| s.hwnd == hwnd) == Some(true));
                if update(|s| {
                    s.modal = false;
                    s.hwnd
                }) != Some(hwnd)
                {
                    return;
                }
                if result.is_err() {
                    error(hwnd);
                    "sop-review-failed"
                } else {
                    "sop-review-print-closed"
                }
            }
            Ok(Err(e)) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
                "sop-review-cancelled"
            }
            _ => {
                error(hwnd);
                "sop-review-failed"
            }
        };
        if key == "sop-review-saved" && read(|s| s.reader.is_some()) == Some(true) {
            reader::back(hwnd);
        }
        update(|s| s.status = Some(key));
        fields::sync(false);
    }
    if read(|s| s.work.is_none() && !s.modal) == Some(true) {
        refresh(hwnd);
    }
}
