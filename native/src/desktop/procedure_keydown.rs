//! Outlined `WM_KEYDOWN` shortcut dispatch for `procedure::dispatch` to keep high-frequency
//! pointer and paint message stack frames compact without changing key handling semantics.
use super::{tasks, State};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, IsWindowVisible, PostMessageW, WM_CLOSE,
};

#[inline(never)]
pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    use super::super::pin_egress_shortcuts as egress;
    let chord = egress::pressed(wp.0 as u32);
    if chord.is_some_and(|pressed| egress::key(hwnd, state, pressed, lp)) {
        return LRESULT(0);
    }
    let control = GetKeyState(VK_CONTROL.0 as i32) < 0;
    let key = wp.0 as u32;
    if key == VK_ESCAPE.0 as u32 && super::super::pin_layer_tree_view::escape(hwnd, state) {
        return LRESULT(0);
    }
    // Delete still belongs to the editor when an annotation or drawing tool is active.
    let delete_pin = key == VK_DELETE.0 as u32 && {
        use crate::editor::Tool;
        let c = state.canvas.borrow();
        c.pinned
            && (c.minified.is_some()
                || c.tool == Tool::Pan
                || (c.tool == Tool::Select && c.selected_indices_ref().is_empty()))
    };
    if key == VK_ESCAPE.0 as u32 || delete_pin {
        let closed = super::super::pin_window::close_on_key(hwnd, state, lp);
        if closed || delete_pin {
            return LRESULT(0);
        }
    }
    if control && key == 0x48 {
        if lp.0 & (1 << 30) == 0 {
            super::super::capture_history_ui::toggle(state);
        }
        return LRESULT(0);
    }
    if control
        && key == b'4' as u32
        && GetKeyState(VK_MENU.0 as i32) >= 0
        && GetKeyState(VK_SHIFT.0 as i32) >= 0
    {
        if lp.0 & (1 << 30) == 0 {
            let _ = super::super::local_ocr_job::start_copy(hwnd, state);
        }
        return LRESULT(0);
    }
    if super::super::procedure_shortcut::tool(hwnd, state, wp.0) {
        return LRESULT(0);
    }
    if control && key == 0x4F {
        super::super::open_image::start(hwnd, state);
        return LRESULT(0);
    }
    if !control && matches!(key, 0x21 | 0x22) {
        super::super::style_input::adjust_sides(state, if key == 0x21 { 1 } else { -1 });
        return LRESULT(0);
    }
    if !control && key == 0x44 {
        super::super::style_input::cycle_dash(state);
        return LRESULT(0);
    }
    if !control && key == 0x46 {
        super::super::style_input::toggle_fill(state);
        return LRESULT(0);
    }
    if !control && key == 0x4F {
        super::super::style_input::cycle_opacity(state);
        return LRESULT(0);
    }
    if !control && key == 0x43 {
        super::super::style_input::choose_color(hwnd, state, GetKeyState(VK_SHIFT.0 as i32) < 0);
        return LRESULT(0);
    }
    if !control && matches!(key, 0xDB | 0xDD) {
        let increment = if key == 0xDD { 1.0 } else { -1.0 };
        if GetKeyState(VK_SHIFT.0 as i32) < 0 {
            super::super::style_input::adjust_radius(hwnd, state, increment);
        } else {
            super::super::style_input::adjust_width(state, increment);
            if state.canvas.borrow().inpaint_hover.is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        return LRESULT(0);
    }
    if control && key == 0x53 {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        super::super::export_job::start(hwnd, state);
        let _ = InvalidateRect(Some(hwnd), None, false);
        return LRESULT(0);
    }
    if !control && matches!(key, 0xBB | 0xBD) {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let factor = if key == 0xBB { 1.1 } else { 1.0 / 1.1 };
        super::super::resize_input::start(
            hwnd,
            state,
            crate::viewport::Point {
                x: factor,
                y: factor,
            },
        );
        return LRESULT(0);
    }
    let (is_select, pinned) = {
        let canvas = state.canvas.borrow();
        (canvas.tool == crate::editor::Tool::Select, canvas.pinned)
    };
    if is_select && control && key == 0x47 && GetKeyState(VK_MENU.0 as i32) >= 0 {
        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let changed = super::super::edit_properties::multi::group_shortcut(
            &mut state.canvas.borrow_mut(),
            shift,
        );
        if changed {
            super::super::tool_panel::refresh(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return LRESULT(0);
    }
    if let Some(pressed) = chord {
        if state.shortcut_policy.borrow().chord("pin.group-new") == Some(pressed) {
            if lp.0 & (1 << 30) == 0
                && pinned
                && !state.group_locked.get()
                && !state.group_hidden.get()
            {
                let _ = super::super::group_menu::execute(
                    hwnd,
                    state,
                    super::super::group_menu::CREATE,
                );
            }
            return LRESULT(0);
        }
        if state.shortcut_policy.borrow().chord("pin.export-vault") == Some(pressed) {
            if lp.0 & (1 << 30) == 0 && pinned && !state.group_hidden.get() {
                let _ = super::super::vault_export::start_pin(hwnd, state);
            }
            return LRESULT(0);
        }
    }
    // Esc delivered to the canvas always cancels; a still-held Ctrl must not suppress it.
    let handled = key == 0x1B
        || if control {
            matches!(key, 0x5A | 0x59 | 0x0D | 0x44)
        } else {
            matches!(key, 0xBC | 0xBE | 0x2E)
        };
    if !handled {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let changed = if control && matches!(key, 0x5A | 0x59) {
        super::super::pin_settings_history::shortcut(hwnd, state, key == 0x59)
    } else {
        let mut canvas = state.canvas.borrow_mut();
        let changed = match (control, wp.0 as u32) {
            (true, 0x44) => canvas.duplicate_selected(),
            (true, 0x0D) => canvas.restyle_target(),
            (_, 0x1B) => {
                tasks::cancel_all(hwnd, state);
                canvas.crop_pending = None;
                canvas.clear_scale_display();
                if neuro_mini_ui::is_toolbar(state.tool_panel.get())
                    && IsWindowVisible(state.tool_panel.get()).as_bool()
                {
                    canvas.cancel_gesture()
                } else {
                    canvas.escape_selection()
                }
            }
            (false, 0x2E) => canvas.delete_target(),
            (false, 0xBC) => canvas.rotate_selected(-15.0),
            (false, 0xBE) => canvas.rotate_selected(15.0),
            _ => false,
        };
        canvas.sync_raster_source();
        changed
    };
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if changed {
        // An empty hit region may receive no WM_PAINT; tool switches must first restore an interactive region.
        if let Err(error) = super::super::crop_window::sync(hwnd, state) {
            eprintln!("native-crop-window: {error}");
        }
        if let Err(error) = super::super::hit_region::update(hwnd, state) {
            *state.error.borrow_mut() = Some(error);
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    LRESULT(0)
}
