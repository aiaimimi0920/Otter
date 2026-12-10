//! Convert only translation clicks to client input; real drags re-enter the native caption move path.
use super::{
    translation_hud as hud, translation_inline_edit as edit, translation_layer as layer, State,
};
use crate::{editor::Tool, viewport::Point};
use std::cell::RefCell;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
#[path = "translation_pointer.rs"]
mod pointer;

#[derive(Default)]
pub(super) struct Input {
    pub(super) edit: RefCell<Option<edit::Edit>>,
    press: RefCell<Option<Press>>,
}

struct Press {
    point: Point,
    block: usize,
    generation: super::translation_export_bake::Frozen,
}

fn allowed(state: &State, pan: bool) -> bool {
    if state.session_end.paused()
        || state.group_hidden.get()
        || state.modals.blocked()
        || state.anim_active.get()
        || state.inline_text.borrow().is_some()
    {
        return false;
    }
    let c = state.canvas.borrow();
    !c.crop_mode
        && !c.blocks_wheel()
        && (!pan
            || c.tool == Tool::Pan
                && !c.ruler.enabled
                && !state.pin_locked.get()
                && !state.group_locked.get()
                && !state.click.active())
        && c.translation.as_ref().is_some_and(|l| l.current(&c, None))
        && state.resolved_display.borrow().is_none()
        && !super::pin_image_wipe::active(state)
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
    allowed(state, true)
        && point(hwnd, lp, true).is_some_and(|(p, _)| {
            let c = state.canvas.borrow();
            let l = c.translation.as_ref().unwrap();
            hud::hit(&c, p).is_some() || !l.peek() && l.hit(c.viewport, p).is_some()
        })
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

pub(super) unsafe fn tab(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> bool {
    if wp.0 != VK_TAB.0 as usize || !matches!(msg, WM_KEYDOWN | WM_KEYUP) {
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
            || [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
                .into_iter()
                .any(|k| GetKeyState(k.0 as i32) < 0))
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

pub(super) unsafe fn cancel(hwnd: HWND, state: &State, cancel_edit: bool) {
    let captured = state.translation_input.press.borrow_mut().take().is_some()
        | update(state, |l| std::mem::take(&mut l.mouse_peek));
    if captured && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if update(state, |l| {
        std::mem::take(&mut l.key_peek) | l.hover.take().is_some()
    }) || captured
    {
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
    let handled = Some(LRESULT(0));
    if msg == WM_TIMER && wp.0 == hud::TIMER {
        let _ = KillTimer(Some(hwnd), hud::TIMER);
        redraw(hwnd, state);
        return handled;
    }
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
    if tab(hwnd, state, msg, wp) {
        return handled;
    }
    pointer::dispatch(hwnd, state, msg, lp)
}

fn report(result: windows::core::Result<()>) {
    if let Err(e) = result {
        eprintln!("native-translation-input: {e}");
    }
}
