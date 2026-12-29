//! Admitted pin setting mutations and keyboard forwarding; lifecycle validation stays with the panel.
use super::*;
use crate::desktop::{
    clipboard_input, pin_settings_geometry, pin_settings_history, rotate_input, tool_panel,
};
pub(super) unsafe fn apply(
    owner: HWND,
    state: &State,
    id: u16,
    current: PinRect,
    value: Option<String>,
    copy: impl FnOnce(HWND, &State, u16) -> Result<()>,
) -> Result<()> {
    match id {
        PIXEL_CRISP | PIXEL_GRID => crate::desktop::pin_pixel_view_input::toggle(owner, state, id),
        text::OCR | text::TRANSLATION => copy(owner, state, id)?,
        BORDER => {
            let active = state.edit_palette.borrow().active;
            let next = state
                .canvas
                .borrow()
                .frame_style
                .toggle(crate::surface_color::Color([
                    f32::from(active.r) / 255.0,
                    f32::from(active.g) / 255.0,
                    f32::from(active.b) / 255.0,
                    f32::from(active.a) / 255.0,
                ]));
            pin_settings_history::style(owner, state, next)?;
        }
        RADIUS => {
            let value = value
                .as_deref()
                .and_then(|s| s.parse::<u8>().ok())
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid frame corner radius"))?;
            let next = state
                .canvas
                .borrow()
                .frame_style
                .with_radius(value)
                .map_err(|message| Error::new(E_INVALIDARG, message))?;
            pin_settings_history::style(owner, state, next)?;
        }
        WIDTH | HEIGHT if state.canvas.borrow().minified.is_none() => {
            let dpi = GetDpiForWindow(owner).max(96);
            let pixels = if id == WIDTH {
                current.width
            } else {
                current.height
            };
            let displayed = pin_settings_geometry::logical(pixels, dpi).clamp(16, 8192);
            let value = value
                .as_deref()
                .and_then(|v| v.parse::<i32>().ok())
                .filter(|v| (displayed.min(32)..=8192).contains(v))
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid pin settings dimension"))?;
            if value == displayed {
                return Ok(());
            }
            let next = if id == WIDTH {
                pin_settings_geometry::width(current, value, dpi)
            } else {
                pin_settings_geometry::height(current, value, dpi)
            }
            .ok_or_else(|| {
                Error::new(E_BOUNDS, "Pin settings dimensions exceed renderer budget")
            })?;
            pin_settings_history::resize(owner, state, next)?;
        }
        OPACITY => {
            let value = value
                .as_deref()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| *v <= 100)
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid pin settings opacity"))?;
            if value == (state.canvas.borrow().window_opacity * 100.0).round() as u32 {
                return Ok(());
            }
            pin_settings_history::opacity(owner, state, value as f32 / 100.0)?;
        }
        FIT if state.canvas.borrow().minified.is_none() => {
            let size = {
                let c = state.canvas.borrow();
                fields::image_size(state, &c)
            };
            if let Some(size) = size {
                let next =
                    pin_settings_geometry::fit(current, size, GetDpiForWindow(owner).max(96))
                        .ok_or_else(|| Error::new(E_BOUNDS, "Invalid fitted pin settings frame"))?;
                pin_settings_history::resize(owner, state, next)?;
            }
        }
        FLIP_X | FLIP_Y | ROTATE_CCW | ROTATE_CW => {
            rotate_input::execute_setting(owner, state, id);
        }
        _ => {}
    }
    tool_panel::refresh(owner);
    Ok(())
}
pub(in crate::desktop) unsafe fn translate(state: &State, message: &MSG) -> bool {
    if crate::desktop::pin_node_inspector_view::is_node_edit(message.hwnd)
        || crate::desktop::pin_layer_tree_view::is_rename_edit(message.hwnd)
    {
        return false;
    }
    if matches!(
        message.message,
        WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_CONTEXTMENU
            | WM_MOUSEWHEEL
            | windows::Win32::UI::Controls::WM_MOUSELEAVE
    ) && (crate::desktop::pin_layer_tree_view::is_tree_window(message.hwnd)
        || crate::desktop::pin_node_inspector_view::is_node_window(message.hwnd))
    {
        return false;
    }
    let panel = state.pin_settings.borrow().panel.clone();
    let Some(panel) = panel.filter(|p| p.contains(message.hwnd)) else {
        return false;
    };
    if let Some(owner) = neuro_mini_ui::owner(state.tool_panel.get()) {
        if crate::desktop::pin_pixel_view_input::translate(owner, message) {
            return true;
        }
        if clipboard_input::translate(owner, message) {
            return true;
        }
    }
    if message.message == WM_KEYDOWN
        && message.wParam.0 == 0x45
        && windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0
    {
        if let Some(owner) = neuro_mini_ui::owner(state.tool_panel.get()) {
            SendMessageW(
                owner,
                message.message,
                Some(message.wParam),
                Some(message.lParam),
            );
            return true;
        }
    }
    panel.translate(message)
}
