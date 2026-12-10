//! Message forwarding must not hold RefCell borrows across reentrant Win32 calls; panics must not cross the ABI.
use super::State;
use crate::editor::Tool;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[path = "procedure_paint.rs"]
mod paint;
pub(super) use paint::resize_frame;
#[path = "procedure_geometry.rs"]
mod geometry;
pub(super) use geometry::{focus_host, logical_point};
#[path = "paint_scope.rs"]
mod paint_scope;
#[path = "procedure_render_recovery.rs"]
pub(super) mod render_recovery;
#[path = "procedure_software_present.rs"]
mod software_present;
#[path = "procedure_tasks.rs"]
mod tasks;
#[path = "procedure_wheel.rs"]
mod wheel;

pub unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| {
        let mut animated = false;
        let result = dispatch(hwnd, msg, wp, lp, &mut animated);
        geometry::after_dispatch(hwnd, msg, lp, animated);
        result
    }) {
        Ok(value) => value,
        Err(_) => {
            PostQuitMessage(1);
            LRESULT(0)
        }
    }
}

unsafe fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, animated: &mut bool) -> LRESULT {
    if msg == WM_NCCREATE {
        #[cfg(test)]
        super::workspace_window_fixture::on_create(hwnd);
        if !super::host_lifetime::attach(hwnd, lp) {
            return LRESULT(0);
        }
        // Default creation saves the initial window title; successful binding does not permit skipping system initialization.
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
    if pointer.is_null() || !(*pointer).lifetime.owns(hwnd) {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let state = &*pointer;
    *animated = state.anim_active.get();
    super::pin_image_wipe::observe(hwnd, state, msg, wp);
    if let Some(result) = super::pin_click_through::input_result(state, msg, wp) {
        return result;
    }
    if super::capture_countdown::dispatch(hwnd, state, msg, wp) {
        return LRESULT(0);
    }
    if super::silent_capture_toast::dispatch(hwnd, state, msg, wp) {
        return LRESULT(0);
    }
    if msg == WM_PAINT && state.render_active.get() {
        // Native presentation can synchronously reenter while Canvas is mutably borrowed.
        // Consume nested paint before even the input observers inspect document state.
        return paint::defer_nested(hwnd, state, true);
    }
    if *animated && super::pin_anim_player::dispatch(hwnd, state, msg, wp) {
        return LRESULT(0);
    }
    if msg == super::window_geometry_wake::MESSAGE {
        // Queued wakes only acknowledge geometry notifications; the application loop still settles without reentering field refresh.
        state.geometry_wake.acknowledge();
        return LRESULT(0);
    }
    if let Some(result) = super::live_pin_document::dispatch(hwnd, state, msg, lp) {
        return result;
    }
    super::extension_shortcuts::observe(state, msg, wp);
    super::pixel_ruler_hud::observe(hwnd, state, msg, lp);
    super::pin_pixel_hover::observe(hwnd, state, msg, lp);
    super::application::chrome::select_node(&state.chrome, hwnd, msg);
    if msg != WM_WINDOWPOSCHANGED {
        super::application::chrome::geometry(&state.chrome, hwnd, msg);
    }
    // A small pin's double click is a restore gesture, not an edit or close.
    // Keep read-only pins recoverable before the lock dispatcher consumes it.
    if matches!(msg, WM_LBUTTONDBLCLK | WM_NCLBUTTONDBLCLK)
        && state.canvas.borrow().minified.is_some()
    {
        if let Some(result) = super::pin_window::dispatch_minified(hwnd, state, msg, lp) {
            return result;
        }
    }
    if let Some(result) = super::group_lock::pin::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::pin_image_wipe::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    // The local measurement owns its drag before cached proxy/caption
    // handling can turn the same press into a modal window move.
    if state.inline_text.borrow().is_none()
        && super::pixel_ruler_hud::gesture(hwnd, state, msg, wp, lp)
    {
        return LRESULT(0);
    }
    if *animated {
        if let Some(result) = super::pin_anim_input::dispatch(hwnd, state, msg, wp, lp) {
            return result;
        }
    }
    if let Some(result) = geometry::before_dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::text_input::inline::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if super::text_input::callout::dispatch(hwnd, state, msg, wp, lp) {
        return LRESULT(0);
    }
    if super::text_input::box_drag::dispatch(hwnd, state, msg, wp, lp) {
        return LRESULT(0);
    }
    if matches!(msg, WM_DESTROY | WM_NCDESTROY) {
        render_recovery::close(hwnd);
        super::open_job::cancel(state);
    }
    if let Some(result) = super::window_geometry_wake::dispatch(hwnd, &state.geometry_wake, msg, lp)
    {
        return result;
    }
    if let Some(result) = super::screen_color::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::global_capture::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::tray::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::group_lock::dispatch(state, msg, wp) {
        return result;
    }
    if let Some(result) = super::drag_input::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::pin_window::dispatch_minified_input(state, msg, wp) {
        return result;
    }
    if let Some(result) = super::tool_panel::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) =
        super::document_window::parameter_panel::dispatch(hwnd, state, msg, wp, lp)
    {
        return result;
    }
    if let Some(result) = super::extension_input::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::clipboard_input::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::node_menu::art_picker::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::host_lifetime::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    if let Some(result) = super::pin_window::dispatch_minified(hwnd, state, msg, lp) {
        return result;
    }
    if let Some(result) = geometry::dispatch(hwnd, state, msg, wp, lp) {
        return result;
    }
    match msg {
        WM_DROPFILES => {
            super::file_drop::receive(hwnd, state, wp);
            LRESULT(0)
        }
        super::window_priority::PRIORITY_CHANGED => {
            super::window_priority::acknowledge(hwnd);
            if let Err(error) = super::priority_input::refresh(hwnd, state, false) {
                eprintln!("native-priority: {error}");
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_RBUTTONDOWN => {
            if !focus_host(hwnd, state) {
                return LRESULT(0);
            }
            if msg == WM_NCLBUTTONDOWN {
                let _ = super::priority_input::refresh(hwnd, state, true);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCHITTEST if state.canvas.borrow().pinned => {
            LRESULT(super::edit_mode::hit_test(hwnd, state, lp) as isize)
        }
        WM_PAINT => paint::paint(hwnd, state),
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                state.canvas.borrow_mut().discard_device();
            } else if state.canvas.borrow().pinned {
                super::pin_window::fit(hwnd, state);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            state.canvas.borrow_mut().cancel_gesture();
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let rect = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if state.canvas.borrow().tool == Tool::Text {
                super::text_input::insert(hwnd, state, logical_point(hwnd, lp));
                return LRESULT(0);
            }
            if !focus_host(hwnd, state) || !super::display_edit::prepare(state) {
                return LRESULT(0);
            }
            if state.canvas.borrow().tool == Tool::Select
                && !state.canvas.borrow().crop_mode
                && GetKeyState(VK_SHIFT.0 as i32) < 0
            {
                let changed = state
                    .canvas
                    .borrow_mut()
                    .toggle_selection_at(logical_point(hwnd, lp));
                if changed {
                    if state.canvas.borrow().marquee.is_some() {
                        SetCapture(hwnd);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            let message_time = GetMessageTime() as u32;
            let _ = super::priority_input::refresh(hwnd, state, true);
            let started = {
                let mut canvas = state.canvas.borrow_mut();
                let time = canvas.message_clock.start(message_time);
                super::edit_mode::pointer_down(state, &mut canvas, logical_point(hwnd, lp), time)
            };
            if started {
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SYSKEYDOWN if super::pin_pixel_view_input::shortcut(hwnd, state, wp, lp) => LRESULT(0),
        WM_SYSKEYDOWN if super::pixel_ruler_hud::shortcut(hwnd, state, wp, lp) => LRESULT(0),
        WM_KEYDOWN if wp.0 == VK_F2.0 as usize => {
            super::text_input::edit_selected(hwnd, state);
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            if {
                let canvas = state.canvas.borrow();
                canvas.crop_mode || !matches!(canvas.tool, Tool::Select | Tool::Text)
            } {
                // CS_DBLCLKS turns the second press into a double-click message; other drawing tools must still start gestures normally.
                return dispatch(hwnd, WM_LBUTTONDOWN, wp, lp, animated);
            }
            super::text_input::edit_at(hwnd, state, logical_point(hwnd, lp));
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let point = logical_point(hwnd, lp);
            let changed = {
                let mut canvas = state.canvas.borrow_mut();
                let time = canvas.message_clock.advance(GetMessageTime() as u32);
                canvas.pointer_move_at(
                    point,
                    GetKeyState(VK_SHIFT.0 as i32) < 0,
                    GetKeyState(VK_CONTROL.0 as i32) < 0,
                    time,
                )
            };
            if changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let changed = {
                let mut canvas = state.canvas.borrow_mut();
                let time = canvas.message_clock.advance(GetMessageTime() as u32);
                canvas.pointer_up_at(
                    logical_point(hwnd, lp),
                    GetKeyState(VK_SHIFT.0 as i32) < 0,
                    GetKeyState(VK_CONTROL.0 as i32) < 0,
                    time,
                )
            };
            super::erase_input::submit(hwnd, state);
            super::resize_input::submit_pending(hwnd, state);
            super::crop_apply::submit(hwnd, state);
            if let Err(error) = super::crop_window::sync(hwnd, state) {
                eprintln!("native-crop-window: {error}");
            }
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CANCELMODE | WM_KILLFOCUS => {
            let changed = state.canvas.borrow_mut().cancel_gesture();
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if state.canvas.borrow_mut().cancel_gesture() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_KEYUP if matches!(wp.0 as u16, 0x10 | 0x11) => {
            let changed = state.canvas.borrow_mut().refresh_constraints(
                GetKeyState(VK_SHIFT.0 as i32) < 0,
                GetKeyState(VK_CONTROL.0 as i32) < 0,
            );
            if changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let control = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let key = wp.0 as u32;
            if key == VK_ESCAPE.0 as u32 && super::pin_window::close_on_escape(hwnd, state, lp) {
                return LRESULT(0);
            }
            if control && key == 0x48 {
                if lp.0 & (1 << 30) == 0 {
                    super::capture_history_ui::toggle(state);
                }
                return LRESULT(0);
            }
            if super::procedure_shortcut::tool(hwnd, state, wp.0) {
                return LRESULT(0);
            }
            if control && key == 0x4F {
                super::open_image::start(hwnd, state);
                return LRESULT(0);
            }
            if !control && matches!(key, 0x21 | 0x22) {
                super::style_input::adjust_sides(state, if key == 0x21 { 1 } else { -1 });
                return LRESULT(0);
            }
            if !control && key == 0x44 {
                super::style_input::cycle_dash(state);
                return LRESULT(0);
            }
            if !control && key == 0x46 {
                super::style_input::toggle_fill(state);
                return LRESULT(0);
            }
            if !control && key == 0x4F {
                super::style_input::cycle_opacity(state);
                return LRESULT(0);
            }
            if !control && key == 0x43 {
                super::style_input::choose_color(hwnd, state, GetKeyState(VK_SHIFT.0 as i32) < 0);
                return LRESULT(0);
            }
            if !control && matches!(key, 0xDB | 0xDD) {
                let increment = if key == 0xDD { 1.0 } else { -1.0 };
                if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                    super::style_input::adjust_radius(hwnd, state, increment);
                } else {
                    super::style_input::adjust_width(state, increment);
                }
                return LRESULT(0);
            }
            if control && key == 0x53 {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                super::export_job::start(hwnd, state);
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
            if !control && matches!(key, 0xBB | 0xBD) {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let factor = if key == 0xBB { 1.1 } else { 1.0 / 1.1 };
                super::resize_input::start(
                    hwnd,
                    state,
                    crate::viewport::Point {
                        x: factor,
                        y: factor,
                    },
                );
                return LRESULT(0);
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
                super::pin_settings_history::shortcut(hwnd, state, key == 0x59)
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
                if let Err(error) = super::crop_window::sync(hwnd, state) {
                    eprintln!("native-crop-window: {error}");
                }
                if let Err(error) = super::hit_region::update(hwnd, state) {
                    *state.error.borrow_mut() = Some(error);
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_NCRBUTTONUP => {
            // Borderless pins drag via HTCAPTION; DefWindowProc does not generate WM_CONTEXTMENU for them.
            let pinned = state.canvas.borrow().pinned;
            if pinned && wp.0 == HTCAPTION as usize {
                // Release the Canvas borrow before reentering the original menu entry, preserving modal/session/drag-out fences and screen coordinates.
                SendMessageW(
                    hwnd,
                    WM_CONTEXTMENU,
                    Some(WPARAM(hwnd.0 as usize)),
                    Some(lp),
                )
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_CONTEXTMENU => {
            if let Err(error) = super::context_menu::show(hwnd, state, lp) {
                eprintln!("native-menu: {error}");
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => wheel::dispatch(hwnd, state, wp, lp),
        WM_CLOSE => {
            match super::application::chrome::hide_pin(hwnd, state) {
                Ok(()) => {
                    let _ = DestroyWindow(hwnd);
                }
                Err(error) => {
                    *state.error.borrow_mut() = Some(error);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if tasks::complete(hwnd, state, wp.0) => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
