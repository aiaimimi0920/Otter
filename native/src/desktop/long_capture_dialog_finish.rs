//! Finish once from trusted frames. Real capture and composition errors remain retryable.
use super::super::finish_route::Registration;
use super::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Draining,
    Composing,
    Closed,
}
pub(super) struct State {
    pub(super) icons: Cell<Option<crate::desktop::desktop_icons::TempHideGuard>>,
    capture: Rc<Cell<bool>>,
    route: RefCell<Option<Registration>>,
    phase: Cell<Phase>,
}
impl State {
    pub fn new(capture: Rc<Cell<bool>>) -> Self {
        Self {
            icons: Cell::new(None),
            capture,
            route: RefCell::new(None),
            phase: Cell::new(Phase::Ready),
        }
    }
    pub fn pending(&self) -> bool {
        self.phase.get() != Phase::Ready
    }
    pub fn retry(&self) {
        self.phase.set(Phase::Ready);
    }
    pub fn interrupt_drain(&self) {
        if self.phase.get() == Phase::Draining {
            self.retry();
        }
    }
    pub unsafe fn install(&self, hwnd: HWND) -> Result<()> {
        *self.route.borrow_mut() = Some(Registration::new(hwnd, self.capture.clone())?);
        Ok(())
    }
    pub unsafe fn accepts(&self, hwnd: HWND, wp: WPARAM, lp: LPARAM) -> bool {
        self.route
            .borrow()
            .as_ref()
            .is_some_and(|route| route.accept(hwnd, wp, lp))
    }
    pub fn detach(&self) -> Result<()> {
        self.route
            .borrow()
            .as_ref()
            .ok_or_else(|| Error::from(E_UNEXPECTED))?
            .detach();
        Ok(())
    }
    pub fn close(&self) {
        self.phase.set(Phase::Closed);
        self.route.borrow_mut().take();
    }
}
pub(super) unsafe fn request(hwnd: HWND, input: &Input) {
    if input.finish.pending() {
        return;
    }
    input.recording.trim.end(false);
    input.finish.phase.set(Phase::Draining);
    input.automatic.borrow_mut().stop();
    if input.recording.enabled() {
        super::recording::finish(hwnd, input);
        return;
    }
    if input.job.borrow().is_pending() {
        waiting(hwnd, input);
        status(hwnd, crate::ui_text::text("long-capture-finish-wait"));
    } else {
        compose(hwnd, input);
    }
}
pub(super) unsafe fn compose(hwnd: HWND, input: &Input) {
    input.finish.phase.set(Phase::Composing);
    let result = {
        let mut job = input.job.borrow_mut();
        if input.recording.enabled() && job.snapshot().unconfirmed_edges() {
            job.compose_first()
        } else if input.recording.has_panoramic() {
            job.compose_trimmed(input.recording.trim.manual.get())
        } else {
            job.compose()
        }
    };
    if result.is_ok() {
        waiting(hwnd, input);
        status(hwnd, crate::ui_text::text("long-capture-stitching"));
    } else {
        input.finish.retry();
        controls(hwnd, input, false);
        status(hwnd, crate::ui_text::text("long-capture-stitch-failed"));
    }
}
pub(super) unsafe fn close(hwnd: HWND, input: &Input) {
    input.recording.cancel();
    input.movement.cancel();
    input.finish.close();
    input.outline.borrow_mut().take();
    input.automatic.borrow_mut().stop();
    input.job.borrow_mut().cancel();
    let _ = KillTimer(Some(hwnd), TIMER);
    overlay::end(hwnd, input, 0);
}
pub(super) fn completed(input: &Input, completion: &Completion, handled: bool) -> bool {
    match input.finish.phase.get() {
        Phase::Draining => {
            let accepted = handled
                || matches!(
                    completion,
                    Completion::Append(Ok(Append::Added { .. } | Append::Duplicate))
                        | Completion::SpatialAppend(Ok(
                            crate::long_capture::SpatialAppend::Added { .. }
                                | crate::long_capture::SpatialAppend::Duplicate
                        ))
                        | Completion::Preview(Ok(_))
                        | Completion::SpatialPreview(Ok(_))
                        | Completion::PanoramicPreview(_)
                );
            // Only the recording scheduler can accept an uncommitted frame for resampling.
            if !accepted {
                input.finish.retry();
                if input.recording.enabled() {
                    input.recording.stop();
                }
            }
            if input.recording.enabled() {
                return false;
            }
            accepted
        }
        Phase::Composing => {
            // Success retires routing at output-commit boundaries; failure retains sessions and requires explicit retry.
            if matches!(
                completion,
                Completion::Compose(Err(_)) | Completion::SpatialCompose(Err(_))
            ) {
                input.finish.retry();
            }
            false
        }
        _ => false,
    }
}
