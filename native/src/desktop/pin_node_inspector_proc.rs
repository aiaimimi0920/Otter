//! Win32 message routing and inline single-row EDIT lifecycle for PinSettings Tab 3 (`节点`).
#[path = "pin_node_inspector_actions.rs"]
mod actions;

use crate::desktop::{
    pin_layer_tree_paint::gdi_rgb,
    pin_node_inspector_layout::{compute_layout, edit_rect, hit_test, px, HitPart},
    pin_node_inspector_model::RowControl,
    pin_node_inspector_paint as paint,
    pin_node_inspector_view::{self, NodeHost},
    tool_panel, State,
};
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging as wm;

pub(in crate::desktop) const EDIT_SUBCLASS: usize = 0x4f54_4e45;

#[cfg(test)]
thread_local! {
    pub(in crate::desktop) static NODE_PAINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) unsafe fn active_state<'a>(host: &NodeHost) -> Option<&'a State> {
    let owner = host.owner.get();
    let ptr = host.state_ptr.get();
    if owner.is_invalid() || ptr.is_null() || !IsWindow(Some(owner)).as_bool() {
        return None;
    }
    let state = &*ptr;
    state.lifetime.owns(owner).then_some(state)
}

pub(super) unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(edit_proc), id);
        let host = std::rc::Rc::from_raw(raw as *const NodeHost);
        host.edit.set(HWND::default());
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    let host = &*pin_node_inspector_view::retain(raw);
    match msg {
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize => {
            commit_inline_edit(host, true);
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            commit_inline_edit(host, false);
            return LRESULT(0);
        }
        WM_KILLFOCUS => {
            let res = DefSubclassProc(hwnd, msg, wp, lp);
            if !host.committing_edit.get() {
                commit_inline_edit(host, true);
            }
            return res;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) unsafe fn commit_inline_edit(host: &NodeHost, accept: bool) {
    if host.committing_edit.replace(true) {
        return;
    }
    let active = host.editing.borrow_mut().take();
    let edit = host.edit.get();
    if !edit.is_invalid() && IsWindow(Some(edit)).as_bool() {
        let _ = ShowWindow(edit, SW_HIDE);
    }
    if accept && !edit.is_invalid() && host.edit.get() == edit {
        if let Some((_row_idx, snap, choice_idx)) = active {
            let len = GetWindowTextLengthW(edit).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            let read = if len > 0 {
                GetWindowTextW(edit, &mut buf).max(0) as usize
            } else {
                0
            };
            let text = String::from_utf16_lossy(&buf[..read]);
            let owner = host.owner.get();
            if let Some(state) = active_state(host) {
                let _ = snap.submit_texts(owner, state, &[(choice_idx, text)]);
                if host.owner.get() == owner {
                    tool_panel::refresh(owner);
                }
            }
        }
    }
    if let Ok(parent) = GetParent(host.edit.get()) {
        let _ = InvalidateRect(Some(parent), None, false);
    }
    host.committing_edit.set(false);
}

pub(super) unsafe fn begin_inline_edit(hwnd: HWND, host: &NodeHost, row_idx: usize) {
    commit_inline_edit(host, true);
    let info = {
        let Ok(snap) = host.snapshot.try_borrow() else {
            return;
        };
        let Some(params) = snap.params.clone() else {
            return;
        };
        let Some(row) = snap.rows.get(row_idx) else {
            return;
        };
        match &row.control {
            RowControl::Number {
                choice_idx,
                text,
                enabled: true,
                ..
            }
            | RowControl::Text {
                choice_idx,
                text,
                enabled: true,
                ..
            } => Some((params, *choice_idx, text.clone())),
            _ => None,
        }
    };
    let Some((params, choice_idx, text)) = info else {
        return;
    };
    let edit = host.edit.get();
    if edit.is_invalid() || !IsWindow(Some(edit)).as_bool() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let row_count = host.snapshot.borrow().rows.len();
    let layout = compute_layout(cr, row_count, dpi);
    let rc = edit_rect(&layout, row_idx, host.scroll.get(), dpi);
    *host.editing.borrow_mut() = Some((row_idx, params, choice_idx));
    let _ = SetWindowTextW(edit, &HSTRING::from(text));
    if host.edit.get() != edit {
        return;
    }
    let _ = SetWindowPos(
        edit,
        Some(HWND_TOP),
        rc.left,
        rc.top,
        (rc.right - rc.left).max(16),
        (rc.bottom - rc.top).max(14),
        SWP_SHOWWINDOW,
    );
    if host.edit.get() != edit {
        return;
    }
    let _ = SetFocus(Some(edit));
    if host.edit.get() != edit {
        return;
    }
    SendMessageW(
        edit,
        0x00B1, /* EM_SETSEL */
        Some(WPARAM(0)),
        Some(LPARAM(-1)),
    );
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe fn paint_client(hwnd: HWND, hdc: HDC, host: &NodeHost) {
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let editing = host.editing.borrow().as_ref().map(|(i, _, _)| *i);
    if let Ok(snap) = host.snapshot.try_borrow() {
        paint::paint(
            hdc,
            cr,
            &snap,
            host.scroll.get(),
            host.hover.get(),
            host.pressed.get(),
            editing,
            dpi,
        );
    }
}

pub(super) unsafe extern "system" fn node_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(node_proc), id);
        if raw != 0 {
            let host_rc = std::rc::Rc::from_raw(raw as *const NodeHost);
            host_rc.state_ptr.set(std::ptr::null());
            host_rc.owner.set(HWND::default());
            if GetPropW(host_rc.root, pin_node_inspector_view::CACHED_NODE).0 == hwnd.0 {
                let _ = RemovePropW(host_rc.root, pin_node_inspector_view::CACHED_NODE);
            }
            let font = host_rc.edit_font.replace(HFONT::default());
            if !font.is_invalid() {
                let _ = DeleteObject(font.into());
            }
            let tip = host_rc.tooltip.replace(HWND::default());
            if !tip.is_invalid() && IsWindow(Some(tip)).as_bool() {
                let _ = DestroyWindow(tip);
            }
        }
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    let host = &*pin_node_inspector_view::retain(raw);
    match msg {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut _);
            // Keep the live EDIT, its focus and draft. The DC owns this stock brush.
            let bg = gdi_rgb(paint::field_rgb());
            SetTextColor(hdc, gdi_rgb(paint::text_rgb()));
            SetBkColor(hdc, bg);
            SetDCBrushColor(hdc, bg);
            return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
        }
        WM_PAINT => {
            #[cfg(test)]
            NODE_PAINTS.set(NODE_PAINTS.get() + 1);
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_invalid() {
                paint_client(hwnd, hdc, host);
            }
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_PRINTCLIENT => {
            let hdc = HDC(wp.0 as *mut _);
            if !hdc.is_invalid() {
                paint_client(hwnd, hdc, host);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !host.tracking_leave.replace(true) {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            let pt = POINT {
                x: (lp.0 as i16) as i32,
                y: ((lp.0 >> 16) as i16) as i32,
            };
            if let Some((start_y, start_s)) = host.scroll_drag.get() {
                let mut cr = RECT::default();
                let _ = GetClientRect(hwnd, &mut cr);
                let dpi = GetDpiForWindow(hwnd).max(96);
                let count = host.snapshot.borrow().rows.len();
                let layout = compute_layout(cr, count, dpi);
                if let Some((_, _, max_s, travel)) =
                    crate::desktop::pin_node_inspector_layout::scrollbar_metrics(
                        &layout,
                        count,
                        host.scroll.get(),
                        dpi,
                    )
                {
                    if let Some(next) = crate::desktop::scrollbar_motion::offset(
                        start_y, start_s, pt.y, max_s, travel,
                    ) {
                        if host.scroll.replace(next) != next {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
                return LRESULT(0);
            }
            if actions::update_scrub(hwnd, host, pt.x) {
                return LRESULT(0);
            }
            let hit = current_hit(hwnd, host, pt);
            if host.hover.replace(hit) != hit {
                pin_node_inspector_view::sync_tooltip(hwnd, host, hit);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            host.tracking_leave.set(false);
            if host.hover.replace(None).is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            commit_inline_edit(host, true);
            let delta = ((wp.0 >> 16) as i16) as i32;
            let dpi = GetDpiForWindow(hwnd).max(96);
            let step = px(28, dpi);
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let count = host.snapshot.borrow().rows.len();
            let layout = compute_layout(cr, count, dpi);
            let view_h = (layout.list.bottom - layout.list.top).max(1);
            let max_s = ((count as i32) * layout.row_stride - view_h).max(0);
            let next = (host.scroll.get() - (delta * step) / 120).clamp(0, max_s);
            if host.scroll.replace(next) != next {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            commit_inline_edit(host, true);
            let pt = POINT {
                x: (lp.0 as i16) as i32,
                y: ((lp.0 >> 16) as i16) as i32,
            };
            {
                let mut cr = RECT::default();
                let _ = GetClientRect(hwnd, &mut cr);
                let dpi = GetDpiForWindow(hwnd).max(96);
                let count = host.snapshot.borrow().rows.len();
                let layout = compute_layout(cr, count, dpi);
                if let Some((_track, thumb, max_s, _)) =
                    crate::desktop::pin_node_inspector_layout::scrollbar_metrics(
                        &layout,
                        count,
                        host.scroll.get(),
                        dpi,
                    )
                    .filter(|(t, _, _, _)| {
                        pt.x >= t.left && pt.x < t.right && pt.y >= t.top && pt.y < t.bottom
                    })
                {
                    host.pressed.set(None);
                    host.hover.set(None);
                    if pt.y >= thumb.top && pt.y < thumb.bottom {
                        host.scroll_drag.set(Some((pt.y, host.scroll.get())));
                        let _ = SetCapture(hwnd);
                    } else {
                        let page = (layout.list.bottom - layout.list.top).max(layout.row_stride);
                        let cur = host.scroll.get();
                        let next = if pt.y < thumb.top {
                            cur.saturating_sub(page)
                        } else {
                            cur.saturating_add(page)
                        }
                        .clamp(0, max_s);
                        host.scroll.set(next);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return LRESULT(0);
                }
            }
            let hit = current_hit(hwnd, host, pt);
            host.pressed.set(hit);
            let _ = SetCapture(hwnd);
            if let Some(HitPart::RowBody(idx)) = hit {
                actions::start_scrub_if_number(host, idx, pt.x);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let pt = POINT {
                x: (lp.0 as i16) as i32,
                y: ((lp.0 >> 16) as i16) as i32,
            };
            // Extract gesture state before ReleaseCapture synchronously dispatches WM_CAPTURECHANGED.
            let was_scroll_drag = host.scroll_drag.replace(None).is_some();
            let down = host.pressed.replace(None);
            let scrubbed = actions::finish_scrub(host);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if was_scroll_drag || scrubbed {
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
            let up = current_hit(hwnd, host, pt);
            let _ = InvalidateRect(Some(hwnd), None, false);
            if down.is_some() && down == up {
                actions::handle_click(hwnd, host, up.unwrap());
            }
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let pt = POINT {
                x: (lp.0 as i16) as i32,
                y: ((lp.0 >> 16) as i16) as i32,
            };
            if let Some(HitPart::RowBody(idx)) = current_hit(hwnd, host, pt) {
                begin_inline_edit(hwnd, host, idx);
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            commit_inline_edit(host, true);
            let pt = POINT {
                x: (lp.0 as i16) as i32,
                y: ((lp.0 >> 16) as i16) as i32,
            };
            if let Some(HitPart::RowBody(idx) | HitPart::RowEye(idx)) = current_hit(hwnd, host, pt)
            {
                let mut sp = pt;
                let _ = ClientToScreen(hwnd, &mut sp);
                actions::handle_right_click(hwnd, host, idx, sp);
            }
            return LRESULT(0);
        }
        wm::WM_CANCELMODE | wm::WM_CAPTURECHANGED => {
            host.scroll_drag.set(None);
            host.pressed.set(None);
            let _ = actions::finish_scrub(host);
            if msg == wm::WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn current_hit(hwnd: HWND, host: &NodeHost, pt: POINT) -> Option<HitPart> {
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let snap = host.snapshot.try_borrow().ok()?;
    let layout = compute_layout(cr, snap.rows.len(), dpi);
    let controls: Vec<&RowControl> = snap.rows.iter().map(|r| &r.control).collect();
    hit_test(&layout, &controls, host.scroll.get(), pt)
}
