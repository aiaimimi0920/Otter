//! Native entry for the radius of subsequently created serial markers; change only session tool configuration without creating edit history.
use super::State;
use crate::editor::Tool;
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, MB_ICONERROR, MB_OK};
pub(super) const COMMAND: usize = 0x1020;
pub(super) unsafe fn show(hwnd: HWND, state: &State) {
    if state.canvas.borrow().minified.is_some() {
        return;
    }
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    let radius = {
        let canvas = state.canvas.borrow();
        if canvas.tool != Tool::Serial {
            return;
        }
        canvas.tool_profiles.serial_radius()
    };
    let Some(value) = super::shape_dialog::show_serial_radius(hwnd, radius.to_string()) else {
        return;
    };
    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    let Some(radius) = crate::shape_value::step(&value).filter(|value| (8..=999).contains(value))
    else {
        crate::desktop::modal_message::show(
            Some(hwnd),
            &windows::core::HSTRING::from(crate::ui_text::text("action-serial-radius")),
            w!("Otter"),
            MB_OK | MB_ICONERROR,
        );
        return;
    };
    let mut canvas = state.canvas.borrow_mut();
    if canvas.tool == Tool::Serial {
        canvas.tool_profiles.set_serial_radius(radius);
    }
}
