//! Arrow nudges belong to the foreground selector's current left drag only.
use super::*;
pub(super) unsafe fn nudge(hwnd: HWND, state: &Selection, key: WPARAM) -> bool {
    if !(0x25..=0x28).contains(&key.0)
        || GetCapture() != hwnd
        || GetForegroundWindow() != hwnd
        || GetKeyState(VK_LBUTTON.0 as i32) >= 0
    {
        return false;
    }
    let mut point = POINT::default();
    if GetCursorPos(&mut point).is_err() || !ScreenToClient(hwnd, &mut point).as_bool() {
        return false;
    }
    let before = state.pointer.get();
    let handled = step(state, key, point, |mut p| {
        ClientToScreen(hwnd, &mut p).as_bool() && SetCursorPos(p.x, p.y).is_ok()
    });
    if handled && state.pointer.get() != before {
        state.hud.schedule(hwnd);
    }
    handled
}
pub(super) unsafe fn step(
    state: &Selection,
    key: WPARAM,
    current: POINT,
    move_cursor: impl FnOnce(POINT) -> bool,
) -> bool {
    let mut model = state.model.get();
    if !model.is_dragging()
        || state.adjusting.get()
        || state.pointer.get() != Some(current)
        || !state
            .last_motion
            .get()
            .is_some_and(|t| t.elapsed() >= std::time::Duration::from_millis(50))
        || GetKeyState(VK_SPACE.0 as i32) < 0
    {
        return false;
    }
    let (dx, dy) = match key.0 {
        0x25 => (-1, 0),
        0x26 => (0, -1),
        0x27 => (1, 0),
        0x28 => (0, 1),
        _ => return false,
    };
    let mut client = RECT::default();
    if GetClientRect(state.outline.get(), &mut client).is_err()
        || client.right <= 0
        || client.bottom <= 0
    {
        return false;
    }
    let next = POINT {
        x: (current.x + dx).clamp(0, client.right - 1),
        y: (current.y + dy).clamp(0, client.bottom - 1),
    };
    if next != current && move_cursor(next) {
        let before = model.rect;
        model.motion(next, false, GetKeyState(VK_SHIFT.0 as i32) < 0);
        state.model.set(model);
        state.pointer.set(Some(next));
        state.redraw_change(before, model.rect);
    }
    true
}
