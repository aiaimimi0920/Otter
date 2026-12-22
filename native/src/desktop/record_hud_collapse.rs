//! Draggable positioning, 4-edge snap (`<= 16px`), and `124×24 DIP` (`76×40` vertical)
//! stateful mini-pill collapse with `150ms` hover dwell expansion.
use super::{layout::*, *};
use crate::desktop::{modal_shell, overlay_board_dock::DockEdge};
use windows::Win32::UI::{
    Controls::WM_MOUSELEAVE,
    Input::KeyboardAndMouse::{
        GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    },
};

pub(in crate::desktop::record_entry) unsafe fn set_capsule_collapsed(
    h: HWND,
    s: &Hud,
    collapse: bool,
) {
    if s.ui.collapsed.get() == collapse {
        return;
    }
    let Some(edge) = s.ui.dock_edge.get() else {
        return;
    };
    s.ui.collapsed.set(collapse);
    s.ui.hover_since.set(None);
    for &(id, ..) in &STRIP_RECTS {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            modal_shell::set_child_visible_quiet(ctl, !collapse && strip_visible(id, true));
        }
    }
    let (ew, eh) = s.ui.expanded_size.get();
    let mon = s.ui.monitor_bounds.get().unwrap_or(s.work);
    if collapse {
        let mut cur = RECT::default();
        let _ = GetWindowRect(h, &mut cur);
        s.ui.expanded_origin.set(POINT {
            x: cur.left,
            y: cur.top,
        });
        let (pw, ph) = match edge {
            DockEdge::Top | DockEdge::Bottom => (modal_shell::px(h, 124), modal_shell::px(h, 24)),
            DockEdge::Left | DockEdge::Right => (modal_shell::px(h, 76), modal_shell::px(h, 40)),
        };
        let (x, y) = match edge {
            DockEdge::Top => (cur.left + (ew - pw) / 2, mon.top),
            DockEdge::Bottom => (cur.left + (ew - pw) / 2, mon.bottom - ph),
            DockEdge::Left => (mon.left, cur.top + (eh - ph) / 2),
            DockEdge::Right => (mon.right - pw, cur.top + (eh - ph) / 2),
        };
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, pw, ph, SWP_NOACTIVATE);
        super::theme::apply_strip_region(h, pw, ph);
    } else {
        let orig = s.ui.expanded_origin.get();
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            orig.x,
            orig.y,
            ew,
            eh,
            SWP_NOACTIVATE,
        );
        super::theme::apply_strip_region(h, ew, eh);
    }
    modal_shell::present_atomic(h);
    let _ = InvalidateRect(Some(h), None, true);
}

pub(super) unsafe fn tick_collapse(h: HWND, s: &Hud) {
    tick_collapse_at(h, s, Instant::now(), || {
        let mut cur = RECT::default();
        let mut pt = POINT::default();
        GetWindowRect(h, &mut cur).is_ok()
            && GetCursorPos(&mut pt).is_ok()
            && PtInRect(&cur, pt).as_bool()
    });
}

pub(in crate::desktop::record_entry) unsafe fn tick_collapse_at(
    h: HWND,
    s: &Hud,
    now: Instant,
    pointer_inside: impl FnOnce() -> bool,
) {
    if s.ui.collapsed.get() {
        if let Some(since) = s.ui.hover_since.get() {
            if !pointer_inside() {
                s.ui.hover_since.set(None);
            } else if now.saturating_duration_since(since) >= Duration::from_millis(150) {
                set_capsule_collapsed(h, s, false);
            }
        }
        return;
    }
    if let Some(since) = s.ui.leave_since.get() {
        if now.saturating_duration_since(since) >= Duration::from_millis(420) {
            if pointer_inside() {
                s.ui.leave_since.set(None);
            } else {
                set_capsule_collapsed(h, s, true);
            }
        }
    }
}

pub(super) unsafe fn handle_pointer(h: HWND, s: &Hud, msg: u32, lp: LPARAM) -> Option<isize> {
    match msg {
        WM_LBUTTONDOWN => {
            if s.ui.collapsed.get() {
                set_capsule_collapsed(h, s, false);
                s.ui.leave_since.set(None);
                return Some(1);
            }
            let pt = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let mut grip_rc = RECT::default();
            let over_grip = GetDlgItem(Some(h), ID_GRIP).is_ok_and(|g| {
                GetWindowRect(g, &mut grip_rc).is_ok() && {
                    let mut sp = pt;
                    let _ = ClientToScreen(h, &mut sp);
                    PtInRect(&grip_rc, sp).as_bool()
                }
            });
            if over_grip || pt.x <= modal_shell::px(h, 18) {
                let mut cur = RECT::default();
                if GetWindowRect(h, &mut cur).is_ok() {
                    let mut sp = pt;
                    let _ = ClientToScreen(h, &mut sp);
                    SetCapture(h);
                    if GetCapture() != h {
                        return None;
                    }
                    s.ui.dragging.set(Some(POINT {
                        x: sp.x - cur.left,
                        y: sp.y - cur.top,
                    }));
                    s.ui.user_moved.set(true);
                    s.ui.leave_since.set(None);
                    return Some(1);
                }
            }
            None
        }
        WM_MOUSEMOVE => {
            if !s.ui.tracking_leave.replace(true) {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    ..Default::default()
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if s.ui.collapsed.get() {
                if s.ui.hover_since.get().is_none() {
                    s.ui.hover_since.set(Some(Instant::now()));
                }
                return Some(1);
            }
            s.ui.leave_since.set(None);
            if let Some(off) = s.ui.dragging.get() {
                let mut sp = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                let _ = ClientToScreen(h, &mut sp);
                let mut cur = RECT::default();
                let _ = GetWindowRect(h, &mut cur);
                let (w, hgt) = (cur.right - cur.left, cur.bottom - cur.top);
                let mon = s.ui.monitor_bounds.get().unwrap_or(s.work);
                let snap = modal_shell::px(h, 16);
                let mut nx = (sp.x - off.x).clamp(mon.left, (mon.right - w).max(mon.left));
                let mut ny = (sp.y - off.y).clamp(mon.top, (mon.bottom - hgt).max(mon.top));
                let edge = if ny <= mon.top + snap {
                    ny = mon.top;
                    Some(DockEdge::Top)
                } else if ny + hgt >= mon.bottom - snap {
                    ny = mon.bottom - hgt;
                    Some(DockEdge::Bottom)
                } else if nx <= mon.left + snap {
                    nx = mon.left;
                    Some(DockEdge::Left)
                } else if nx + w >= mon.right - snap {
                    nx = mon.right - w;
                    Some(DockEdge::Right)
                } else {
                    None
                };
                s.ui.dock_edge.set(edge);
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOPMOST),
                    nx,
                    ny,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
                if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                    fo.sync_header();
                }
                return Some(1);
            }
            None
        }
        WM_LBUTTONUP => {
            if s.ui.dragging.take().is_some() {
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                return Some(1);
            }
            None
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if s.ui.dragging.take().is_some() && msg == WM_CANCELMODE && GetCapture() == h {
                let _ = ReleaseCapture();
            }
            None
        }
        WM_MOUSELEAVE => {
            s.ui.tracking_leave.set(false);
            s.ui.hover_since.set(None);
            if s.job.borrow().is_some()
                && s.ui.dock_edge.get().is_some()
                && !s.ui.collapsed.get()
                && s.ui.dragging.get().is_none()
            {
                let mut cur = RECT::default();
                let mut pt = POINT::default();
                let still_inside = GetWindowRect(h, &mut cur).is_ok()
                    && GetCursorPos(&mut pt).is_ok()
                    && PtInRect(&cur, pt).as_bool();
                if !still_inside {
                    s.ui.leave_since.set(Some(Instant::now()));
                }
            }
            Some(0)
        }
        _ => None,
    }
}
