//! Win32 message and command adapter for unified Region crop/expand, StripCut, and StripInsert.
use super::{mode_for_command, region_box, Canvas, Mode, RESET};
use crate::win_prelude::windowsandmessaging::*;
use crate::{desktop::State, editor::Tool};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient, UpdateWindow};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, ReleaseCapture, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
};

/// Intercept active crop drag and handle-cursor messages from `procedure_geometry::before_dispatch`.
pub(in crate::desktop) unsafe fn dispatch_drag(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let destroying = matches!(msg, WM_DESTROY | WM_NCDESTROY);
    if destroying
        || matches!(
            msg,
            WM_CANCELMODE | WM_KILLFOCUS | WM_CAPTURECHANGED | WM_DPICHANGED
        )
    {
        super::preview::hide(state);
        if state
            .canvas
            .try_borrow_mut()
            .is_ok_and(|mut c| c.crop_drag.is_some() && c.cancel_gesture())
            && !destroying
        {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return None;
    }
    if msg == WM_SETCURSOR && (lp.0 & 0xffff) == HTCLIENT as isize {
        if let Some(cur) = state
            .canvas
            .try_borrow()
            .ok()
            .and_then(|c| cursor_for_hover(hwnd, &c))
            .and_then(|i| LoadCursorW(None, i).ok())
        {
            SetCursor(Some(cur));
            return Some(LRESULT(1));
        }
    }
    if !state
        .canvas
        .try_borrow()
        .is_ok_and(|c| c.crop_drag.is_some())
    {
        return None;
    }
    if matches!(msg, WM_RBUTTONDOWN | WM_RBUTTONUP)
        || matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) && wp.0 == VK_ESCAPE.0 as usize
    {
        state.canvas.borrow_mut().cancel_gesture();
        super::preview::hide(state);
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return Some(LRESULT(0));
    }
    match msg {
        WM_LBUTTONUP => {
            let mut before = RECT::default();
            let has_before = GetWindowRect(hwnd, &mut before).is_ok();
            let dpi_scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let (alt, shift, ctrl) = (
                GetKeyState(VK_MENU.0 as i32) < 0,
                GetKeyState(VK_SHIFT.0 as i32) < 0,
                GetKeyState(VK_CONTROL.0 as i32) < 0,
            );
            let raw_time = GetMessageTime() as u32;
            let pt = super::super::procedure::logical_point(hwnd, lp);
            let changed = {
                let mut canvas = state.canvas.borrow_mut();
                if let Some(d) = canvas.crop_drag.as_mut() {
                    d.dpi_scale = dpi_scale;
                }
                canvas.set_crop_alt(alt);
                canvas.set_crop_shift(shift);
                let time = canvas.message_clock.advance(raw_time);
                canvas.pointer_up_at(pt, shift, ctrl, time)
            };
            super::super::crop_apply::submit(hwnd, state);
            sync_window_or_close(hwnd, state, false);
            super::preview::hide(state);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let mut after = RECT::default();
            if changed && has_before && GetWindowRect(hwnd, &mut after).is_ok() && before == after {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE => {
            let dpi_scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let (alt, shift) = (
                GetKeyState(VK_MENU.0 as i32) < 0,
                GetKeyState(VK_SHIFT.0 as i32) < 0,
            );
            let mut samples = [(
                GetMessageTime() as u32,
                super::super::procedure::logical_point(hwnd, lp),
            ); 32];
            let count = coalesce_moves(hwnd, &mut samples);
            let changed = {
                let mut canvas = state.canvas.borrow_mut();
                if let Some(d) = canvas.crop_drag.as_mut() {
                    d.dpi_scale = dpi_scale;
                } else {
                    return Some(LRESULT(0));
                }
                let mut moved = canvas.set_crop_alt(alt) | canvas.set_crop_shift(shift);
                for &(raw_t, pt) in &samples[..count] {
                    if canvas.crop_drag.is_none() {
                        break;
                    }
                    canvas.last_pointer_time = canvas.message_clock.advance(raw_t);
                    moved |= canvas.move_crop(pt);
                }
                moved
            };
            if changed {
                refresh_drag_visuals(hwnd, state);
            }
            Some(LRESULT(0))
        }
        WM_SYSKEYDOWN | WM_SYSKEYUP | WM_KEYDOWN | WM_KEYUP
            if wp.0 == VK_MENU.0 as usize || wp.0 == VK_SHIFT.0 as usize =>
        {
            let down = matches!(msg, WM_SYSKEYDOWN | WM_KEYDOWN);
            let mut c = state.canvas.borrow_mut();
            let changed = if wp.0 == VK_MENU.0 as usize {
                c.set_crop_alt(down)
            } else {
                c.set_crop_shift(down)
            };
            drop(c);
            if changed {
                refresh_drag_visuals(hwnd, state);
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// Coalesce only contiguous front-of-queue WM_MOUSEMOVE events with zero RefCell borrow held,
/// stopping immediately before WM_LBUTTONUP, Escape, or any other queued input event.
unsafe fn coalesce_moves(hwnd: HWND, out: &mut [(u32, crate::viewport::Point); 32]) -> usize {
    let mut n = 1usize;
    if !InSendMessage().as_bool() {
        let mut p = MSG::default();
        while n < out.len()
            && PeekMessageW(&mut p, Some(hwnd), WM_KEYFIRST, WM_MOUSELAST, PM_NOREMOVE).as_bool()
            && p.message == WM_MOUSEMOVE
            && PeekMessageW(&mut p, Some(hwnd), WM_MOUSEMOVE, WM_MOUSEMOVE, PM_REMOVE).as_bool()
        {
            out[n] = (
                p.time,
                super::super::procedure::logical_point(hwnd, p.lParam),
            );
            n += 1;
        }
    }
    n
}

unsafe fn refresh_drag_visuals(hwnd: HWND, state: &State) {
    super::ghost::sync(hwnd, state);
    super::preview::sync(hwnd, state);
    let _ = InvalidateRect(Some(hwnd), None, false);
    if IsWindowVisible(hwnd).as_bool() {
        let _ = UpdateWindow(hwnd);
    }
}

unsafe fn sync_window_or_close(hwnd: HWND, state: &State, update_hit: bool) {
    let mut res = super::super::crop_window::sync(hwnd, state);
    if res.is_ok() && update_hit {
        res = super::super::hit_region::update(hwnd, state);
    }
    if let Err(error) = res {
        *state.error.borrow_mut() = Some(error);
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

unsafe fn cursor_for_hover(hwnd: HWND, c: &Canvas) -> Option<windows::core::PCWSTR> {
    if !c.crop_mode || c.crop_strip.mode != Mode::Rect || c.minified.is_some() {
        return None;
    }
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_ok() && ScreenToClient(hwnd, &mut pt).as_bool() {
        let lp = LPARAM(((pt.x as u32 & 0xffff) | ((pt.y as u32 & 0xffff) << 16)) as isize);
        let lpt = super::super::procedure::logical_point(hwnd, lp);
        Some(
            region_box::visible_rect(c)
                .and_then(|v| region_box::hit_handle(v, c.viewport, lpt))
                .map_or(IDC_CROSS, region_box::Handle::cursor),
        )
    } else {
        Some(IDC_CROSS)
    }
}

pub(in crate::desktop) unsafe fn command(hwnd: HWND, state: &State, command: usize) {
    apply_command(hwnd, state, command, false);
}

pub(in crate::desktop) unsafe fn select_from_menu(hwnd: HWND, state: &State, command: usize) {
    apply_command(hwnd, state, command, true);
}

unsafe fn apply_command(hwnd: HWND, state: &State, command: usize, force_enable: bool) {
    let target_mode = mode_for_command(command);
    if (target_mode.is_none() && command != RESET)
        || state.group_locked.get()
        || super::super::rotate_input::busy(state)
    {
        return;
    }
    if command == RESET && !super::super::display_edit::prepare_crop(state) {
        return;
    }
    super::preview::hide(state);
    let mut canvas = state.canvas.borrow_mut();
    let (active, prev_mode) = (canvas.crop_mode, canvas.crop_strip.mode);
    canvas.select_tool(Tool::Select);
    if let Some(mode) = target_mode {
        canvas.crop_strip.mode = mode;
        canvas.crop_mode = force_enable || prev_mode != mode || !active;
    } else {
        super::super::crop_apply::prepare(&mut canvas, None);
    }
    let keep_dibs = canvas.crop_mode;
    drop(canvas);
    if !keep_dibs {
        *state.crop_dibs.borrow_mut() = Default::default();
    }
    super::super::crop_apply::submit(hwnd, state);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    sync_window_or_close(hwnd, state, true);
    let _ = InvalidateRect(Some(hwnd), None, false);
}
