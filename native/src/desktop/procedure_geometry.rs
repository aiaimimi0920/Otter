//! Prepare wheel frames before HWND geometry commits; afterward retain default size notifications for viewport/shared-chrome adaptation.
use super::State;
use crate::win_prelude::windowsandmessaging::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, SetFocus};

/// Focus restoration must recheck lifetime after synchronous native notifications.
pub(in crate::desktop) unsafe fn focus_host(hwnd: HWND, state: &State) -> bool {
    if state.inline_text.borrow().is_none() {
        let focus = GetFocus();
        if focus != hwnd && (!focus.is_invalid() || GetActiveWindow() == hwnd) {
            let _ = SetFocus(Some(hwnd));
        }
    }
    state.lifetime.owns(hwnd)
}

pub(super) unsafe fn after_dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, animated: bool) {
    if animated && !matches!(msg, WM_DESTROY | WM_NCDESTROY | WM_NCCREATE) {
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if let Some(state) = state.as_ref().filter(|s| s.lifetime.owns(hwnd)) {
            super::super::pin_anim_player::reconcile(hwnd, state);
        }
    }
    // Tab commands publish their own frame and refresh the strip only on tool changes.
    use super::super::{pin_settings, tool_panel};
    if msg == tool_panel::EXECUTE
        && lp.0 == neuro_mini_ui::PANEL
        && matches!(
            wp.0 as u16,
            pin_settings::TAB_SETTINGS | pin_settings::TAB_LAYERS | pin_settings::TAB_NODE
        )
    {
        return;
    }
    // Focus/activation transitions while PinSettings is open (both activating from
    // an inactive desktop and handing focus from the pin to its owned popup) change
    // no tool or property and must not trigger redundant PinSettings rebuilds.
    // Moving focus off the activated owner also sends IME context notifications.
    // Leave native IME handling intact; skip only the post-dispatch projection.
    if matches!(
        msg,
        WM_ACTIVATEAPP
            | WM_ACTIVATE
            | WM_NCACTIVATE
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_IME_SETCONTEXT
            | WM_IME_NOTIFY
    ) && super::super::host_lifetime::owns(hwnd)
    {
        let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State);
        if pin_settings::is_open(state) {
            return;
        }
    }
    if should_refresh_tool_panel(hwnd, msg, lp) {
        super::super::tool_panel::refresh(hwnd);
    }
}

pub(in crate::desktop) unsafe fn logical_point(hwnd: HWND, lp: LPARAM) -> crate::viewport::Point {
    let scale = 96.0 / windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(1) as f32;
    crate::viewport::Point {
        x: lp.0 as i16 as f32 * scale,
        y: (lp.0 >> 16) as i16 as f32 * scale,
    }
}

/// Performance audit optimization (Tier 2.2):
/// Skip post-message `tool_panel::refresh` on uncommitted geometry probes (`WM_WINDOWPOSCHANGING`, `WM_NCCALCSIZE`),
/// pure read-only hit-test/cursor/background queries (`WM_NCHITTEST`, `WM_SETCURSOR`, `WM_ERASEBKGND`, `WM_GETICON`)
/// that fire at 240–480Hz before every mouse event, and drag-only position updates.
pub(super) unsafe fn should_refresh_tool_panel(hwnd: HWND, msg: u32, lp: LPARAM) -> bool {
    if !super::super::host_lifetime::owns(hwnd)
        || matches!(
            msg,
            WM_WINDOWPOSCHANGING
                | WM_NCCALCSIZE
                | WM_NCHITTEST
                | WM_SETCURSOR
                | WM_ERASEBKGND
                | WM_GETICON
                | super::super::clipboard_input::MOVE_COPY
                | super::super::window_geometry_wake::MESSAGE
        )
    {
        return false;
    }
    let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State);
    if matches!(msg, WM_MOUSEMOVE | WM_PAINT)
        && (state.pin_image_wipe.dragging()
            || state.canvas.try_borrow().is_ok_and(|c| {
                c.crop_drag.is_some() || c.inpaint_draft.is_some() || c.inpaint_hover.is_some()
            }))
    {
        return false;
    }
    !state.session_end.paused() && !drag_position_only(state, msg, lp)
}

// System dragging uses only the attached windows' existing geometry-following path. Preserve default message dispatch and queued wakes,
// but they must not repeatedly recalculate tool/settings fields; size, DPI, task, and drag-end refreshes remain unchanged.
pub(super) unsafe fn drag_position_only(state: &State, msg: u32, lp: LPARAM) -> bool {
    if !crate::desktop::pin_window::animation::moving(state)
        && !crate::desktop::pin_edge_hide::animating(state)
    {
        return false;
    }
    match msg {
        WM_MOVING | WM_MOVE => true,
        WM_WINDOWPOSCHANGED if lp.0 != 0 => {
            let flags = (*(lp.0 as *const WINDOWPOS)).flags;
            flags.contains(SWP_NOSIZE)
                && (flags & (SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_HIDEWINDOW)).0 == 0
        }
        _ => false,
    }
}

pub(super) unsafe fn before_dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    crate::desktop::pin_shake_input::observe(hwnd, state, msg, wp);
    if let Some(res) = crate::desktop::pin_edge_hide::observe(hwnd, state, msg, wp) {
        return Some(res);
    }
    crate::desktop::pin_window::preview::click_dispatch(hwnd, state, msg, wp, lp)
        .or_else(|| crate::desktop::pin_window::animation::dispatch(hwnd, state, msg, wp))
        .or_else(|| crate::desktop::session_end::dispatch(hwnd, state, msg, wp, lp))
        .or_else(|| crate::desktop::crop_input::dispatch_drag(hwnd, state, msg, wp, lp))
}

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if !matches!(
        msg,
        WM_NCCALCSIZE | WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED
    ) {
        return None;
    }
    let result = DefWindowProcW(hwnd, msg, wp, lp);
    if state.lifetime.owns(hwnd) {
        if msg == WM_WINDOWPOSCHANGING && lp.0 != 0 && state.pin_resize.rect.get().is_none() {
            let pos = &*(lp.0 as *const WINDOWPOS);
            let mut old = RECT::default();
            if !pos.flags.contains(SWP_NOMOVE | SWP_NOSIZE) && GetWindowRect(hwnd, &mut old).is_ok()
            {
                let (x, y) = if pos.flags.contains(SWP_NOMOVE) {
                    (old.left, old.top)
                } else {
                    (pos.x, pos.y)
                };
                // Ordinary movement also prepares the target border before host position takes effect, rather than chasing the moved old image with a white border.
                let size = if pos.flags.contains(SWP_NOSIZE) {
                    (old.right - old.left, old.bottom - old.top)
                } else {
                    (pos.cx, pos.cy)
                };
                if size.0 > 0 && size.1 > 0 {
                    crate::desktop::pin_window::movement::position(
                        hwnd,
                        state,
                        crate::pin_geometry::PinRect {
                            x,
                            y,
                            width: size.0 as u32,
                            height: size.1 as u32,
                        },
                    );
                    crate::desktop::application::chrome::zoom_frame(
                        &state.chrome,
                        hwnd,
                        crate::pin_geometry::PinRect {
                            x,
                            y,
                            width: size.0 as u32,
                            height: size.1 as u32,
                        },
                    );
                }
            }
        } else if msg == WM_NCCALCSIZE {
            crate::desktop::pin_window::presentation::before_geometry(hwnd, state, wp, lp);
        } else if msg == WM_WINDOWPOSCHANGED && state.pin_resize.rect.get().is_none() {
            // The default procedure first dispatches WM_SIZE and adapts the viewport; only then may transparent overlays synchronously trigger host painting.
            crate::desktop::application::chrome::geometry(&state.chrome, hwnd, msg);
            crate::desktop::tool_panel::follow(hwnd, state, msg);
            crate::desktop::pin_palette_dock::follow(hwnd, state);
            crate::desktop::device_authorization_ui::share::follow(hwnd, state);
        }
    }
    Some(result)
}
