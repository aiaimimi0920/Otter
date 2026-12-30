//! Finish once from trusted frames. Real capture and composition errors remain retryable.
use super::super::finish_route::Registration;
use super::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Draining,
    Choosing,
    Exporting,
    Composing,
    Closed,
}
pub(super) struct State {
    pub(super) icons: Cell<Option<crate::desktop::desktop_icons::TempHideGuard>>,
    direct: Cell<bool>,
    lifetime: Rc<()>,
    capture: Rc<Cell<bool>>,
    route: RefCell<Option<Registration>>,
    phase: Cell<Phase>,
}
impl State {
    pub fn new(capture: Rc<Cell<bool>>) -> Self {
        Self {
            icons: Cell::new(None),
            direct: Cell::new(false),
            lifetime: Rc::new(()),
            capture,
            route: RefCell::new(None),
            phase: Cell::new(Phase::Ready),
        }
    }
    pub fn pending(&self) -> bool {
        self.phase.get() != Phase::Ready
    }
    pub fn retry(&self) {
        self.direct.set(false);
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
pub(super) const CHOOSE_PNG: u32 = WM_APP + 0x5c7;

pub(super) unsafe fn button(hwnd: HWND, input: &Input, lp: LPARAM) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    if !input.finish.pending()
        && input.recording.has_panoramic()
        && lp.0 != 0
        && GetDlgItem(Some(hwnd), 1).is_ok_and(|button| button.0 as isize == lp.0)
        && GetAsyncKeyState(VK_SHIFT.0 as i32) < 0
    {
        input.finish.direct.set(true);
    }
    request(hwnd, input);
}

pub(super) unsafe fn request(hwnd: HWND, input: &Input) {
    if input.finish.pending() {
        return;
    }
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
    if input.finish.direct.get() {
        // Unwind the scheduler before opening the nested common dialog loop.
        input.finish.phase.set(Phase::Choosing);
        controls(hwnd, input, false);
        if PostMessageW(Some(hwnd), CHOOSE_PNG, WPARAM(0), LPARAM(0)).is_err() {
            input.finish.retry();
            controls(hwnd, input, false);
            status(hwnd, tr("long-capture-stitch-failed"));
        }
        return;
    }
    input.finish.phase.set(Phase::Composing);
    let result = {
        let mut job = input.job.borrow_mut();
        if input.recording.enabled() && job.snapshot().unconfirmed_edges() {
            job.compose_first()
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
pub(super) unsafe fn choose(hwnd: HWND) {
    let pointer = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *const Input;
    let token = {
        let Some(input) = pointer.as_ref() else {
            return;
        };
        if input.finish.phase.get() != Phase::Choosing {
            return;
        }
        input.finish.phase.set(Phase::Exporting);
        Rc::downgrade(&input.finish.lifetime)
    };
    let selected = direct_png::choose(hwnd);
    // Closing the recorder during the modal loop can retire both HWND and
    // boxed Input. Reject recycled handles before touching the session again.
    if token.upgrade().is_none()
        || GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) != pointer as isize
    {
        return;
    }
    let input = &*pointer;
    if input.finish.phase.get() != Phase::Exporting {
        return;
    }
    match selected {
        Ok(Some(path)) => {
            let queued = input
                .job
                .borrow_mut()
                .export_panorama(move |session, cancel| {
                    direct_png::prepare(&path, session, cancel)
                });
            if queued.is_ok() {
                waiting(hwnd, input);
                status(hwnd, tr("long-capture-stitching"));
                return;
            }
            status(hwnd, tr("long-capture-stitch-failed"));
        }
        Ok(None) => status(hwnd, tr("long-capture-png-cancelled")),
        Err(e) => ui::status_error(hwnd, "long-capture-failed", e),
    }
    input.finish.retry();
    controls(hwnd, input, false);
}
pub(super) unsafe fn publish(
    hwnd: HWND,
    input: &Input,
    prepared: std::result::Result<crate::long_capture::job::Publish, String>,
) {
    if input.finish.phase.get() != Phase::Exporting {
        return;
    }
    match prepared.and_then(|commit| commit()) {
        Ok(()) => close(hwnd, input),
        Err(error) => {
            input.finish.retry();
            controls(hwnd, input, false);
            ui::status_error(hwnd, "long-capture-failed", error);
        }
    }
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
