//! Live local dragging exclusively owns capture; calculate from initial screen coordinates instead of accumulating error in the moving client area.
use super::super::pin::edge_hide;
use super::*;
use crate::pin_geometry::PinRect;
use otter_core::pin_edge_hide::DragTracker;

#[derive(Clone, Copy)]
pub(in crate::desktop::composition::live::window) struct Drag {
    rect: PinRect,
    pointer: (i32, i32),
    resize: bool,
    moved: bool,
    owner: u64,
}
pub(in crate::desktop::composition::live::window) unsafe fn cancel(hwnd: HWND, state: &State) {
    state.drag_starting.set(false);
    end_capture(hwnd, state);
}
unsafe fn end_capture(hwnd: HWND, state: &State) -> Option<DragTracker> {
    // Detach both owners before ReleaseCapture synchronously reenters WM_CAPTURECHANGED.
    state.drag.take()?;
    let tracker = state.pin.edge_hide.take_drag();
    let revision = state.drag_revision.get();
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    tracker.filter(|_| state.drag_revision.get() == revision)
}
unsafe fn screen_point(hwnd: HWND, lp: LPARAM) -> Option<(i32, i32)> {
    let mut point = POINT {
        x: lp.0 as u16 as i16 as i32,
        y: (lp.0 >> 16) as u16 as i16 as i32,
    };
    ClientToScreen(hwnd, &mut point)
        .as_bool()
        .then_some((point.x, point.y))
}
pub(in crate::desktop::composition::live::window) unsafe fn handle(
    hwnd: HWND,
    state: &State,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    let terminal = matches!(
        message,
        WM_KILLFOCUS
            | WM_CANCELMODE
            | WM_ENTERMENULOOP
            | WM_SYSCOMMAND
            | WM_CLOSE
            | WM_DESTROY
            | WM_NCDESTROY
    ) || (message == WM_ACTIVATE && wp.0 & 0xffff == WA_INACTIVE as usize)
        || (message == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize)
        || (message == WM_SHOWWINDOW && wp.0 == 0)
        || (message == WM_CAPTURECHANGED
            && state.drag.get().is_some()
            && HWND(lp.0 as *mut _) != hwnd);
    if terminal {
        cancel(hwnd, state);
        return false;
    }
    if state.drag.get().is_some() {
        if state.closed.get()
            || state.group_locked.get()
            || state.group_hidden.get()
            || GetCapture() != hwnd
        {
            cancel(hwnd, state);
            return false;
        }
        if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) && wp.0 == VK_ESCAPE.0 as usize {
            cancel(hwnd, state);
            return true;
        }
        if message == WM_KEYDOWN
            && wp.0 == 0x43
            && pressed(VK_CONTROL)
            && !pressed(VK_MENU)
            && !pressed(VK_LWIN)
            && !pressed(VK_RWIN)
        {
            super::super::pin::queue_key(hwnd, state, wp, lp, true);
            return true;
        }
        if message == WM_LBUTTONUP {
            let snap = state.drag.get();
            update(hwnd, state, lp);
            let after = state.drag.get();
            if after.map(|d| d.owner) == snap.map(|d| d.owner) {
                let moved = after.is_some_and(|d| d.moved);
                let resize = after.is_some_and(|d| d.resize);
                let Some(tracker) = end_capture(hwnd, state) else {
                    return true;
                };
                edge_hide::on_drag_end(
                    hwnd,
                    state,
                    tracker,
                    moved,
                    resize,
                    crate::desktop::pin_edge_hide::live_prefs(),
                );
            }
            return true;
        }
        if matches!(message, WM_RBUTTONUP | WM_MBUTTONUP) {
            return true;
        }
        if message == WM_MOUSEMOVE {
            update(hwnd, state, lp);
            return true;
        }
        // Do not allow wheel events or a second button to create another local geometry operation within the same capture transaction.
        if matches!(
            message,
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN
        ) {
            return true;
        }
    }
    if message != WM_LBUTTONDOWN
        || (!pressed(VK_MENU) && !super::super::menu::corner(hwnd, state, lp))
        || pressed(VK_CONTROL)
        || (pressed(VK_SHIFT) && !pressed(VK_MENU))
        || pressed(VK_LWIN)
        || pressed(VK_RWIN)
    {
        return false;
    }
    if super::super::menu::corner(hwnd, state, lp) {
        super::super::pin::select(hwnd, state);
    }
    begin_with(
        hwnd,
        state,
        lp,
        pressed(VK_MENU) && pressed(VK_SHIFT),
        || input::suspend(hwnd, state),
    )
}
unsafe fn begin_with(
    hwnd: HWND,
    state: &State,
    lp: LPARAM,
    resize: bool,
    retire_source: impl FnOnce(),
) -> bool {
    // Revoking source input may reenter synchronously; an inner begin cannot overwrite an unfinished ownership handoff.
    if state.drag_starting.replace(true) {
        return true;
    }
    retire_source();
    if !state.drag_starting.replace(false) {
        return true;
    }
    if state.closed.get() || state.group_locked.get() || state.group_hidden.get() {
        return true;
    }
    let (Ok(rect), Some(pointer)) = (client_rect(hwnd), screen_point(hwnd, lp)) else {
        return true;
    };
    let owner = state.drag_revision.get().wrapping_add(1);
    state.drag_revision.set(owner);
    state.drag.set(Some(Drag {
        rect,
        pointer,
        resize,
        moved: false,
        owner,
    }));
    SetCapture(hwnd);
    if !state.drag.get().is_some_and(|d| d.owner == owner) {
        return true;
    }
    if GetCapture() == hwnd {
        edge_hide::on_drag_start(hwnd, state, pointer);
    } else {
        cancel(hwnd, state);
    }
    true
}
unsafe fn update(hwnd: HWND, state: &State, lp: LPARAM) {
    let (Some(mut drag), Some(pointer)) = (state.drag.get(), screen_point(hwnd, lp)) else {
        return;
    };
    // Use the event's screen point (including button-up), not a later cursor poll.
    edge_hide::on_drag_move(state, pointer);
    let revision = state.drag_revision.get().wrapping_add(1);
    state.drag_revision.set(revision);
    let current = || {
        state.drag_revision.get() == revision
            && state.drag.get().is_some()
            && !state.closed.get()
            && !state.group_locked.get()
            && !state.group_hidden.get()
            && GetCapture() == hwnd
    };
    let delta = (
        i64::from(pointer.0) - i64::from(drag.pointer.0),
        i64::from(pointer.1) - i64::from(drag.pointer.1),
    );
    if !drag.moved && delta.0 * delta.0 + delta.1 * delta.1 <= 9 {
        return;
    }
    drag.moved = true;
    state.drag.set(Some(drag));
    if drag.resize {
        if let Some(next) = crate::pin_geometry::resize_drag(drag.rect, delta) {
            if place_while(hwnd, next, current).is_err() && current() {
                cancel(hwnd, state);
            }
        }
        return;
    }
    let x = i64::from(drag.rect.x) + delta.0;
    let y = i64::from(drag.rect.y) + delta.1;
    let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
        return;
    };
    if place_while(hwnd, PinRect { x, y, ..drag.rect }, current).is_err() && current() {
        cancel(hwnd, state);
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "composition_live_drag_tests.rs"]
mod tests;
