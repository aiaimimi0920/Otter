//! Subclass message handler, modifier multi-select, and 3-zone / cross-Pin Shift-drag gestures for the Godot SceneTree HWND.
//! No RefCell borrow is ever held across Win32 calls or action dispatches, and FFI callbacks catch unwinds.
#[path = "pin_layer_tree_menu.rs"]
mod menu;
#[cfg(test)]
pub(in crate::desktop) use menu::{
    dispatch_menu_command_for_test, menu_items as menu_items_for_test, MENU_COPY_TO_PIN,
    MENU_DELETE_LAYERS, MENU_DETACH_TO_PIN, MENU_MERGE_ALL_LAYERS, MENU_MERGE_LAYERS,
    MENU_UNLINK_SOURCE,
};

use super::{actions, paint, paint::HitPart, DragGesture, TreeHost, CACHED_TREE, TREE_SUBCLASS};
use crate::desktop::application::pin_layer_actions::preview;
use crate::editor::scene_tree::{DropZone, FlatSceneRow, SceneNodeId};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::{
        BeginPaint, ClientToScreen, EndPaint, InvalidateRect, ScreenToClient, HDC, PAINTSTRUCT,
    },
    UI::{
        Controls::WM_MOUSELEAVE,
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetCapture, GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE,
            TRACKMOUSEEVENT, VK_CONTROL, VK_SHIFT,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass},
        WindowsAndMessaging::*,
    },
};

#[cfg(test)]
thread_local! {pub(in crate::desktop) static PAINTS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
const MK_SHIFT_MASK: usize = 0x0004;
const MK_CONTROL_MASK: usize = 0x0008;

fn lparam_pt(lp: LPARAM) -> POINT {
    POINT {
        x: (lp.0 as i16) as i32,
        y: ((lp.0 >> 16) as i16) as i32,
    }
}

fn inside_rect(r: RECT, pt: POINT) -> bool {
    pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
}

unsafe fn key_modifiers(wp: WPARAM) -> (bool, bool) {
    let ctrl = (wp.0 & MK_CONTROL_MASK) != 0 || GetKeyState(VK_CONTROL.0 as i32) < 0;
    let shift = (wp.0 & MK_SHIFT_MASK) != 0 || GetKeyState(VK_SHIFT.0 as i32) < 0;
    (ctrl, shift)
}

pub(super) unsafe extern "system" fn tree_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    ptr: usize,
) -> LRESULT {
    catch_unwind(AssertUnwindSafe(|| route_tree(hwnd, msg, wp, lp, ptr))).unwrap_or(LRESULT(0))
}

unsafe fn route_tree(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, ptr: usize) -> LRESULT {
    if ptr == 0 {
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    // Modal menus and capture changes can synchronously destroy the subclass.
    Rc::increment_strong_count(ptr as *const TreeHost);
    let hold = Rc::from_raw(ptr as *const TreeHost);
    let host = &*hold;
    match msg {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_SETCURSOR => {
            if let Ok(cursor) = LoadCursorW(None, IDC_ARROW) {
                let _ = SetCursor(Some(cursor));
            }
            return LRESULT(1);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            #[cfg(test)]
            PAINTS.set(PAINTS.get() + 1);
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
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as i32;
            let dpi = GetDpiForWindow(hwnd).max(96);
            let step = paint::px(26, dpi);
            host.scroll
                .set((host.scroll.get() - (delta * step) / 120).max(0));
            if let Some(state) = menu::active_state(host) {
                super::refresh_snapshot(hwnd, host, state, dpi);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            handle_mouse_move(hwnd, host, wp, lparam_pt(lp));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            host.tracking_leave.set(false);
            if host
                .snapshot
                .try_borrow_mut()
                .is_ok_and(|mut s| s.hover.take().is_some())
            {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            handle_left_down(hwnd, host, wp, lparam_pt(lp));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            handle_left_up(hwnd, host, wp, lparam_pt(lp));
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            menu::focus_owner(host);
            menu::ensure_right_click_row_selected(hwnd, host, lparam_pt(lp));
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let mut screen_pt = lparam_pt(lp);
            if ClientToScreen(hwnd, &mut screen_pt).as_bool() {
                menu::show_context_menu(hwnd, host, screen_pt);
            }
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            let screen_pt = if lp.0 == -1 {
                let mut p = POINT { x: 12, y: 24 };
                let _ = ClientToScreen(hwnd, &mut p);
                p
            } else {
                let p = lparam_pt(lp);
                let mut client_pt = p;
                if ScreenToClient(hwnd, &mut client_pt).as_bool() {
                    menu::ensure_right_click_row_selected(hwnd, host, client_pt);
                }
                p
            };
            menu::show_context_menu(hwnd, host, screen_pt);
            return LRESULT(0);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            host.scroll_drag.set(None);
            preview::cancel(host.owner.get());
            if msg == WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if let Ok(mut drag) = host.drag.try_borrow_mut() {
                drag.take();
            }
            if host
                .snapshot
                .try_borrow_mut()
                .is_ok_and(|mut s| s.dragging.take().is_some() | s.drop_hint.take().is_some())
            {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            preview::cancel(host.owner.get());
            if let Ok(vp) = GetParent(hwnd) {
                if let Ok(root) = GetParent(vp) {
                    let _ = RemovePropW(root, CACHED_TREE);
                }
            }
            let _ = RemoveWindowSubclass(hwnd, Some(tree_proc), TREE_SUBCLASS);
            drop(Rc::from_raw(ptr as *const TreeHost));
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn handle_mouse_move(hwnd: HWND, host: &TreeHost, wp: WPARAM, pt: POINT) {
    if !host.tracking_leave.replace(true) {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        });
    }
    let (_, shift) = key_modifiers(wp);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let layout = paint::compute_layout(cr, dpi);
    if let Some(drag) = host.scroll_drag.get() {
        let count = host.snapshot.try_borrow().map_or(0, |s| s.rows.len());
        if let Some(next) = paint::layout::scrollbar_drag_to(&layout, count, drag, pt.y, dpi) {
            host.scroll.set(next);
            if let Some(state) = menu::active_state(host) {
                super::refresh_snapshot(hwnd, host, state, dpi);
            }
        }
        return;
    }
    let outside = !inside_rect(cr, pt);
    let (changed, cross_pin) = {
        let mut changed = false;
        let mut cross_pin = false;
        if let (Ok(mut snap), Ok(mut drag)) =
            (host.snapshot.try_borrow_mut(), host.drag.try_borrow_mut())
        {
            if let Some(d) = drag.as_mut() {
                let dist = ((pt.x - d.start.x).abs()).max((pt.y - d.start.y).abs());
                if !d.active && dist >= paint::px(4, dpi) {
                    d.active = true;
                    snap.dragging = Some(d.source_id.clone());
                    changed = true;
                }
                if d.active {
                    cross_pin = shift && outside && !d.drag_nodes.is_empty();
                    let new_hint = if cross_pin {
                        None
                    } else {
                        compute_drop_hint(&layout, &snap.rows, snap.scroll, &d.source_id, pt)
                    };
                    if snap.drop_hint != new_hint {
                        snap.drop_hint = new_hint;
                        changed = true;
                    }
                }
            } else {
                let hit = paint::hit_test(&layout, &snap.rows, snap.scroll, pt, dpi);
                if snap.hover != hit {
                    snap.hover = hit;
                    changed = true;
                }
            }
        }
        (changed, cross_pin)
    };
    let owner = host.owner.get();
    if cross_pin {
        let mut screen = pt;
        if ClientToScreen(hwnd, &mut screen).as_bool() {
            let nodes = host.drag.borrow().as_ref().map(|d| d.drag_nodes.clone());
            if nodes.is_some() {
                preview::request(owner, screen, nodes);
            }
        }
    } else if changed
        || outside
        || host
            .drag
            .borrow()
            .as_ref()
            .is_some_and(|d| d.active && host.snapshot.borrow().drop_hint.is_none())
    {
        let drop = host.snapshot.try_borrow().ok().and_then(|s| {
            let (idx, zone) = s.drop_hint?;
            Some((s.dragging.clone()?, s.rows.get(idx)?.id.clone(), zone))
        });
        if let (Some((src, dst, zone)), Some(state)) = (drop, menu::active_state(host)) {
            let _ = preview::reorder(owner, state, &src, &dst, zone);
        } else {
            preview::cancel(owner);
        }
    }
    if let Ok(cursor) = LoadCursorW(None, if cross_pin { IDC_HAND } else { IDC_ARROW }) {
        let _ = SetCursor(Some(cursor));
    }
    if changed {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe fn handle_left_down(hwnd: HWND, host: &TreeHost, wp: WPARAM, pt: POINT) {
    menu::focus_owner(host);
    let (ctrl, shift) = key_modifiers(wp);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let layout = paint::compute_layout(cr, dpi);
    let row_count = host.snapshot.try_borrow().map_or(0, |s| s.rows.len());
    if let Some(hit) =
        paint::layout::scrollbar_press(&layout, row_count, host.scroll.get(), pt, dpi)
    {
        match hit {
            paint::layout::ScrollHit::Drag(y, s) => {
                host.scroll_drag.set(Some((y, s)));
                let _ = SetCapture(hwnd);
            }
            paint::layout::ScrollHit::Jump(next) => {
                host.scroll.set(next);
                if let Some(state) = menu::active_state(host) {
                    super::refresh_snapshot(hwnd, host, state, dpi);
                }
            }
        }
        return;
    }
    let (hit, row_info) = if let Ok(snap) = host.snapshot.try_borrow() {
        let hit = paint::hit_test(&layout, &snap.rows, snap.scroll, pt, dpi);
        let info = match hit {
            Some(HitPart::Row(idx)) => snap.rows.get(idx).map(|r| {
                let multi_selected =
                    r.selected && snap.rows.iter().filter(|x| x.selected).count() > 1;
                (
                    r.id.clone(),
                    r.id != SceneNodeId::Root && !r.effective_locked,
                    multi_selected,
                )
            }),
            _ => None,
        };
        (hit, info)
    } else {
        (None, None)
    };
    let Some((row_id, draggable, multi_selected)) = row_info else {
        menu::handle_non_row_click(host, hit, true);
        return;
    };
    let deferred_click = if multi_selected && !ctrl {
        Some((row_id.clone(), shift))
    } else {
        if let Some(state) = menu::active_state(host) {
            actions::select_node_modified(host.owner.get(), state, row_id.clone(), ctrl, shift);
        }
        None
    };
    if !draggable {
        return;
    }
    let mut drag_nodes = host
        .snapshot
        .try_borrow()
        .ok()
        .map(|snap| {
            snap.rows
                .iter()
                .filter(|r| r.selected && r.id != SceneNodeId::Root && !r.effective_locked)
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if drag_nodes.is_empty() {
        drag_nodes.push(row_id.clone());
    }
    if let Ok(mut drag) = host.drag.try_borrow_mut() {
        *drag = Some(DragGesture {
            source_id: row_id,
            drag_nodes,
            deferred_click,
            start: pt,
            active: false,
        });
    }
    let _ = SetCapture(hwnd);
}

unsafe fn handle_left_up(hwnd: HWND, host: &TreeHost, wp: WPARAM, pt: POINT) {
    if host.scroll_drag.replace(None).is_some() {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        return;
    }
    let (_, shift) = key_modifiers(wp);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let layout = paint::compute_layout(cr, dpi);
    let outside = !inside_rect(cr, pt);
    // Extract drag state BEFORE ReleaseCapture, which synchronously dispatches WM_CAPTURECHANGED.
    let (was_active_drag, deferred_click, drop_op, cross_pin_nodes) = {
        let finished = host.drag.try_borrow_mut().ok().and_then(|mut d| d.take());
        match finished {
            Some(d) if d.active => {
                let cross = (shift && outside && !d.drag_nodes.is_empty()).then_some(d.drag_nodes);
                let op = host.snapshot.try_borrow_mut().ok().and_then(|mut snap| {
                    snap.dragging = None;
                    let (dst_idx, zone) = snap.drop_hint.take()?;
                    if cross.is_some() {
                        return None;
                    }
                    Some((d.source_id, snap.rows.get(dst_idx)?.id.clone(), zone))
                });
                (true, None, op, cross)
            }
            other => {
                if let Ok(mut snap) = host.snapshot.try_borrow_mut() {
                    snap.dragging = None;
                    snap.drop_hint = None;
                }
                (false, other.and_then(|d| d.deferred_click), None, None)
            }
        }
    };
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    preview::cancel(host.owner.get());
    if was_active_drag {
        if let Some(state) = menu::active_state(host) {
            if let Some(nodes) = cross_pin_nodes {
                let mut screen_pt = pt;
                if ClientToScreen(hwnd, &mut screen_pt).as_bool() {
                    actions::enqueue_shift_drag_layers_to_point(
                        host.owner.get(),
                        state,
                        nodes,
                        screen_pt,
                    );
                }
            } else if let Some((src, dst, zone)) = drop_op {
                actions::drop_node(host.owner.get(), state, &src, &dst, zone);
            }
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    } else if let Some((id, shift_up)) = deferred_click {
        if let Some(state) = menu::active_state(host) {
            actions::select_node_modified(host.owner.get(), state, id, false, shift_up);
        }
    } else {
        let hit = host
            .snapshot
            .try_borrow()
            .ok()
            .and_then(|snap| paint::hit_test(&layout, &snap.rows, snap.scroll, pt, dpi));
        menu::handle_non_row_click(host, hit, false);
    }
}

unsafe fn paint_client(hwnd: HWND, hdc: HDC, host: &TreeHost) {
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let dpi = GetDpiForWindow(hwnd).max(96);
    if let Some(snap) = host.snapshot.try_borrow().ok().map(|s| s.clone()) {
        paint::paint(hdc, cr, &snap, dpi);
    }
}

fn is_in_subtree(rows: &[FlatSceneRow], src_idx: usize, dst_idx: usize) -> bool {
    if dst_idx <= src_idx {
        return dst_idx == src_idx;
    }
    let Some(src_depth) = rows.get(src_idx).map(|r| r.depth) else {
        return false;
    };
    rows[src_idx + 1..=dst_idx]
        .iter()
        .all(|r| r.depth > src_depth)
}

fn compute_drop_hint(
    layout: &paint::Layout,
    rows: &[FlatSceneRow],
    scroll: i32,
    source_id: &SceneNodeId,
    pt: POINT,
) -> Option<(usize, DropZone)> {
    if !inside_rect(layout.tree, pt) {
        return None;
    }
    let rel_y = pt.y - layout.tree.top + scroll;
    if rel_y < 0 {
        return None;
    }
    let idx = (rel_y / layout.row_h) as usize;
    let target = rows.get(idx)?;
    if &target.id == source_id {
        return None;
    }
    if let Some(src_idx) = rows.iter().position(|r| &r.id == source_id) {
        if is_in_subtree(rows, src_idx, idx) {
            return None;
        }
    }
    if target.id == SceneNodeId::Root {
        return Some((idx, DropZone::Inside));
    }
    let within = (rel_y % layout.row_h) as f32 / (layout.row_h.max(1) as f32);
    let zone = if within < 0.33 {
        DropZone::Before
    } else if within > 0.67 {
        DropZone::After
    } else {
        DropZone::Inside
    };
    Some((idx, zone))
}
