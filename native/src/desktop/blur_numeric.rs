//! Exact numeric entry for selected blur intensity; after the modal returns, verify original document, selection, and intensity before submitting the existing background task.
use super::{canvas::Canvas, numeric_style::Kind, State};
use crate::{blur_job::Request, editor::DocumentStamp};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
pub(super) const COMMAND: usize = 0x1049;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "blur_numeric_tests.rs"]
mod tests;
struct Pending {
    stamp: DocumentStamp,
    index: usize,
    strength: f32,
}
impl Pending {
    fn capture(canvas: &Canvas, previous: Option<&Request>) -> Option<Self> {
        Some(Self {
            stamp: canvas.editor.document_stamp(),
            index: canvas.selected_index()?,
            strength: super::blur_selection::current(canvas, previous)?,
        })
    }
    fn request(self, canvas: &Canvas, previous: Option<&Request>, text: &str) -> Option<Request> {
        if !self.stamp.matches(&canvas.editor)
            || canvas.selected_index() != Some(self.index)
            || super::blur_selection::current(canvas, previous)? != self.strength
        {
            return None;
        }
        super::blur_selection::absolute(canvas, previous, Kind::BlurStrength.parse(text)?)
    }
}
pub(super) unsafe fn show(hwnd: HWND, state: &State) {
    if !super::tool_panel_availability::Availability::capture(state)
        .is_some_and(|value| value.allows(COMMAND))
    {
        return;
    }
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    let previous = state.blur_job.borrow().current_request().cloned();
    let Some(pending) = Pending::capture(&state.canvas.borrow(), previous.as_ref()) else {
        return;
    };
    let value =
        super::shape_dialog::show_numeric(hwnd, pending.strength.to_string(), Kind::BlurStrength);
    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    if let Some(value) = value {
        let previous = state.blur_job.borrow().current_request().cloned();
        let request = pending.request(&state.canvas.borrow(), previous.as_ref(), &value);
        if let Some(request) = request {
            super::blur_input::submit(hwnd, state, request);
        }
    }
}
