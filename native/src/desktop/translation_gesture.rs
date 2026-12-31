//! Convert only translation clicks to client input; real drags re-enter the native caption move path.
use super::{
    extension_input::OcrClick, translation_inline_edit as edit, translation_layer as layer, State,
};
use crate::{editor::Tool, viewport::Point};
use std::{cell::RefCell, sync::Arc};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, SendMessageW, HTCAPTION, WM_CANCELMODE, WM_CAPTURECHANGED, WM_DESTROY,
    WM_DPICHANGED, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOVE, WM_NCLBUTTONDOWN, WM_NCMOUSEMOVE, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SHOWWINDOW, WM_SIZE,
};
#[path = "translation_pointer.rs"]
mod pointer;

#[derive(Default)]
pub(super) struct Input {
    pub(super) edit: RefCell<Option<edit::Edit>>,
    press: RefCell<Option<Press>>,
    // Click history must not keep an old raster or its pixel lease alive.
    last_click: RefCell<Option<(OcrClick, Arc<()>)>>,
}

struct Press {
    point: Point,
    block: usize,
    generation: Arc<()>,
    double: bool,
}

pub(super) fn allowed(state: &State, editing: bool) -> bool {
    if state.session_end.paused()
        || state.group_hidden.get()
        || !super::capture_input::exclusive_available(state)
        || state.anim_active.get()
        || state.inline_text.borrow().is_some()
    {
        return false;
    }
    let c = state.canvas.borrow();
    !c.crop_mode
        && !c.blocks_wheel()
        && (!editing
            || c.pin_move_ready()
                && !c.ruler.enabled
                && !state.pin_locked.get()
                && !state.group_locked.get()
                && !state.click.active())
        && c.translation.as_ref().is_some_and(|l| l.current(&c, None))
        && state.resolved_display.borrow().is_none()
        && !super::pin_image_wipe::active(state)
}

pub(super) fn can_interact(state: &State) -> bool {
    let panel = state.tool_panel.get();
    allowed(state, true) && {
        let c = state.canvas.borrow();
        if unsafe { IsWindowVisible(panel).as_bool() } {
            c.tool == Tool::Select && c.selection_enabled
        } else {
            c.translation.as_ref().is_some_and(|l| l.blocks.ocr_only)
        }
    }
}

unsafe fn point(hwnd: HWND, lp: LPARAM, screen: bool) -> Option<(Point, POINT)> {
    let raw = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let mut client = raw;
    if screen && !ScreenToClient(hwnd, &mut client).as_bool() {
        return None;
    }
    let mut location = raw;
    if !screen && !ClientToScreen(hwnd, &mut location).as_bool() {
        return None;
    }
    let scale = 96. / GetDpiForWindow(hwnd).max(1) as f32;
    Some((
        Point {
            x: client.x as f32 * scale,
            y: client.y as f32 * scale,
        },
        location,
    ))
}

pub(super) unsafe fn screen_hit(hwnd: HWND, state: &State, lp: LPARAM) -> bool {
    can_interact(state)
        && !modifiers()
        && point(hwnd, lp, true)
            .is_some_and(|(p, _)| pointer::hit(&state.canvas.borrow(), p).is_some())
}

pub(super) unsafe fn modifiers() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|k| GetKeyState(k.0 as i32) < 0)
}

/// The official OCR renderer owns selection but has no translation layer. Prepare
/// its edit geometry only once a completed click is known not to be a drag.
pub(super) unsafe fn edit_ocr_row(
    hwnd: HWND,
    state: &State,
    lp: LPARAM,
    row: usize,
) -> windows::core::Result<bool> {
    if modifiers() || !super::extension_overlay::current(state) {
        return Ok(false);
    }
    let Some((p, screen)) = point(hwnd, lp, false) else {
        return Ok(false);
    };
    let mounted = state
        .canvas
        .borrow()
        .translation
        .as_ref()
        .is_some_and(|l| l.blocks.ocr_only);
    let temporary = if !mounted {
        let Some(layer) = super::local_ocr_inline::attachment_layer(state, row, p)? else {
            return Ok(false);
        };
        let generation = layer.render.clone();
        state.canvas.borrow_mut().translation = Some(layer);
        Some(generation)
    } else {
        None
    };
    let target = {
        let c = state.canvas.borrow();
        pointer::hit(&c, p).filter(|&i| {
            c.translation
                .as_ref()
                .is_some_and(|l| l.blocks.items[i].index == row)
        })
    };
    let result = target.map_or(Ok(()), |i| edit::begin_at(hwnd, state, i, Some(screen)));
    let mut active = state.translation_input.edit.borrow_mut();
    if let Some(generation) = temporary {
        let mut c = state.canvas.borrow_mut();
        if c.translation
            .as_ref()
            .is_some_and(|l| l.render == generation)
        {
            if let Some(edit) = active.as_mut() {
                edit.temporary_ocr = true;
            } else {
                c.translation = None;
            }
        }
    }
    result.map(|_| active.is_some())
}

fn update(state: &State, f: impl FnOnce(&mut layer::Layer) -> bool) -> bool {
    state
        .canvas
        .borrow_mut()
        .translation
        .as_mut()
        .is_some_and(f)
}

unsafe fn redraw(hwnd: HWND, state: &State) {
    if let Err(error) = layer::redraw(hwnd, state) {
        eprintln!("native-translation-input: {error}");
    }
}

fn peek_key(msg: u32, wp: WPARAM) -> bool {
    wp.0 == VK_F8.0 as usize && matches!(msg, WM_KEYDOWN | WM_KEYUP)
}

pub(super) unsafe fn keyboard_peek(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> bool {
    if !peek_key(msg, wp) {
        return false;
    }
    let down = msg == WM_KEYDOWN;
    let held = state
        .canvas
        .borrow()
        .translation
        .as_ref()
        .is_some_and(|l| l.key_peek);
    if !held
        && (!down
            || !allowed(state, false)
            || state.translation_input.edit.borrow().is_some()
            || modifiers())
    {
        return false;
    }
    if update(state, |l| std::mem::replace(&mut l.key_peek, down) != down) {
        redraw(hwnd, state);
    }
    true
}

fn moved(a: Point, b: Point) -> bool {
    (a.x - b.x).hypot(a.y - b.y) >= 3.
}

pub(super) unsafe fn leave_edit_mode(hwnd: HWND, state: &State) -> windows::core::Result<()> {
    edit::finish(hwnd, state, true)?;
    state.translation_input.last_click.borrow_mut().take();
    update(state, |l| l.target.take().is_some());
    Ok(())
}

pub(super) unsafe fn cancel(hwnd: HWND, state: &State, cancel_edit: bool) {
    let captured = state.translation_input.press.borrow_mut().take().is_some();
    state.translation_input.last_click.borrow_mut().take();
    if captured && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if update(state, |l| {
        let held = std::mem::take(&mut l.key_peek);
        if cancel_edit {
            (l.target.take().is_some() | std::mem::take(&mut l.toolbar_peek)) || held
        } else {
            held
        }
    }) {
        redraw(hwnd, state);
    }
    if cancel_edit {
        let _ = edit::finish(hwnd, state, false);
    }
}

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if let Some(result) = edit::message(hwnd, state, msg, wp, lp) {
        return Some(result);
    }
    if msg == WM_MOVE {
        report(edit::follow(hwnd, state));
    }
    let handled = Some(LRESULT(0));
    let hiding = msg == WM_SHOWWINDOW && wp.0 == 0;
    if (hiding
        || matches!(
            msg,
            WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS | WM_DESTROY | WM_DPICHANGED | WM_SIZE
        ))
        && !(msg == WM_KILLFOCUS && state.translation_input.edit.borrow().is_some())
    {
        cancel(
            hwnd,
            state,
            hiding || matches!(msg, WM_DESTROY | WM_DPICHANGED | WM_SIZE),
        );
        return None;
    }
    if keyboard_peek(hwnd, state, msg, wp) {
        return handled;
    }
    pointer::dispatch(hwnd, state, msg, lp)
}

fn report(result: windows::core::Result<()>) {
    if let Err(e) = result {
        eprintln!("native-translation-input: {e}");
    }
}
