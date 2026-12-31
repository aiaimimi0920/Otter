//! Win32 child HWND hosting the full-panel Godot-style SceneTree inside PinSettings without outer window resize or Settings-tab churn.
use super::{
    pin_layer_tree_actions as actions,
    pin_layer_tree_paint::{self as paint, Snapshot},
    State,
};
use crate::editor::scene_tree::SceneNodeId;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{GetWindowSubclass, SetWindowSubclass};

#[path = "pin_layer_tree_proc.rs"]
mod proc;
#[path = "pin_layer_tree_tips.rs"]
mod tips;
pub(in crate::desktop) use proc::rename::is_rename_edit;
#[cfg(test)]
pub(in crate::desktop) use proc::{
    dispatch_menu_command_for_test, menu_items_for_test, MENU_COPY_TO_PIN, MENU_DELETE_LAYERS,
    MENU_DETACH_TO_PIN, MENU_MERGE_ALL_LAYERS, MENU_MERGE_LAYERS, MENU_UNLINK_SOURCE, PAINTS,
};

const TREE_SUBCLASS: usize = 0x4f54_4c54;
const TREE_CTRL_ID: i32 = 0x4f54;
const CACHED_TREE: windows::core::PCWSTR = w!("Otter.PinSettings.LayerTree");

struct DragGesture {
    source_id: SceneNodeId,
    drag_nodes: Vec<SceneNodeId>,
    deferred_click: Option<(SceneNodeId, bool)>,
    start: POINT,
    active: bool,
}

struct TreeHost {
    viewport: HWND,
    tab: HWND,
    owner: Cell<HWND>,
    state_ptr: Cell<*const State>,
    scroll: Cell<i32>,
    scroll_drag: Cell<Option<(i32, i32)>>,
    tracking_leave: Cell<bool>,
    drag: RefCell<Option<DragGesture>>,
    snapshot: RefCell<Snapshot>,
    tips: RefCell<Option<tips::Tips>>,
}

unsafe fn visible_bit(hwnd: HWND) -> bool {
    GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0
}

pub(super) unsafe fn hide_if_present(root: HWND) -> Result<()> {
    super::pin_node_inspector_view::hide_if_present(root);
    let custom_visible = tree_window(root).is_some_and(|t| visible_bit(t))
        || super::pin_node_inspector_view::node_window(root).is_some_and(|n| visible_bit(n));
    if custom_visible {
        if let Some(tab) = find_ctrl(root, i32::from(super::pin_settings::TAB_SETTINGS) * 4) {
            if let Ok(vp) = GetParent(tab) {
                switch_custom_page(vp, None)?;
            }
        }
    }
    Ok(())
}

pub(super) unsafe fn sync(root: HWND, owner: HWND, state: &State) -> Result<()> {
    let cached = tree_window(root).and_then(|tree| {
        let mut ptr = 0;
        if !GetWindowSubclass(tree, Some(proc::tree_proc), TREE_SUBCLASS, Some(&mut ptr)).as_bool()
            || ptr == 0
        {
            return None;
        }
        let host = &*(ptr as *const TreeHost);
        (IsChild(root, host.viewport).as_bool() && IsChild(host.viewport, host.tab).as_bool())
            .then_some((host.tab, host.viewport))
    });
    let Some((tab_hwnd, viewport)) = cached.or_else(|| {
        let tab = find_ctrl(root, i32::from(super::pin_settings::TAB_SETTINGS) * 4)?;
        Some((tab, GetParent(tab).ok()?))
    }) else {
        return Err(Error::new(E_HANDLE, "Missing settings viewport"));
    };
    let dpi = GetDpiForWindow(owner).max(96);

    let mut tree = HWND(GetPropW(root, CACHED_TREE).0);
    if tree.is_invalid() || !IsChild(viewport, tree).as_bool() {
        let created = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WS_CHILD
                | WS_TABSTOP
                | WS_CLIPCHILDREN
                | WS_CLIPSIBLINGS
                | WINDOW_STYLE(windows::Win32::System::SystemServices::SS_NOTIFY.0),
            0,
            0,
            10,
            10,
            Some(viewport),
            Some(HMENU(TREE_CTRL_ID as *mut _)),
            None,
            None,
        )?;
        let host = Rc::new(TreeHost {
            viewport,
            tab: tab_hwnd,
            owner: Cell::new(owner),
            state_ptr: Cell::new(state as *const State),
            scroll: Cell::new(0),
            scroll_drag: Cell::new(None),
            tracking_leave: Cell::new(false),
            drag: RefCell::new(None),
            tips: RefCell::new(None),
            snapshot: RefCell::new(Snapshot {
                rows: Vec::new(),
                scroll: 0,
                hover: None,
                dragging: None,
                drop_hint: None,
                enabled: [false; 3],
                pressed: None,
            }),
        });
        let raw = Rc::into_raw(host) as usize;
        if !SetWindowSubclass(created, Some(proc::tree_proc), TREE_SUBCLASS, raw).as_bool() {
            drop(Rc::from_raw(raw as *const TreeHost));
            let _ = DestroyWindow(created);
            return Err(Error::new(E_FAIL, "Cannot subclass layer tree"));
        }
        if let Err(e) = SetPropW(root, CACHED_TREE, Some(HANDLE(created.0)))
            .and_then(|_| super::file_drop::attach_panel(created, owner))
        {
            let _ = DestroyWindow(created);
            return Err(e);
        }
        tree = created;
    }

    let entering = !visible_bit(tree);
    let mut tab_wr = RECT::default();
    let mut vp_cr = RECT::default();
    GetWindowRect(tab_hwnd, &mut tab_wr)?;
    GetClientRect(viewport, &mut vp_cr)?;
    {
        let mut bl = POINT {
            x: tab_wr.left,
            y: tab_wr.bottom,
        };
        let _ = ScreenToClient(viewport, &mut bl);
        let top = bl.y.clamp(0, vp_cr.bottom);
        let target = RECT {
            left: 0,
            top,
            right: vp_cr.right.max(10),
            bottom: vp_cr.bottom.max(top + 10),
        };
        let mut cur = RECT::default();
        let mut cur_tl = POINT::default();
        let same_rect = if GetWindowRect(tree, &mut cur).is_ok() {
            cur_tl.x = cur.left;
            cur_tl.y = cur.top;
            let _ = ScreenToClient(viewport, &mut cur_tl);
            cur_tl.x == target.left
                && cur_tl.y == target.top
                && (cur.right - cur.left) == (target.right - target.left)
                && (cur.bottom - cur.top) == (target.bottom - target.top)
        } else {
            false
        };
        let is_top = GetWindow(viewport, GW_CHILD).ok() == Some(tree);
        // On reopen mini-ui can lay out and re-show fields while the hidden
        // root still retains a tree with its own WS_VISIBLE bit set.
        if !visible_bit(tree) || !visible_bit(root) {
            switch_custom_page(viewport, Some((tree, target)))?;
        } else if !same_rect || !is_top {
            SetWindowPos(
                tree,
                Some(HWND_TOP),
                target.left,
                target.top,
                target.right - target.left,
                target.bottom - target.top,
                SWP_NOACTIVATE,
            )?;
        }
    }

    let mut ptr = 0usize;
    if GetWindowSubclass(tree, Some(proc::tree_proc), TREE_SUBCLASS, Some(&mut ptr)).as_bool()
        && ptr != 0
    {
        Rc::increment_strong_count(ptr as *const TreeHost);
        let hold = Rc::from_raw(ptr as *const TreeHost);
        let host = &*hold;
        host.owner.set(owner);
        host.state_ptr.set(state as *const State);
        refresh_snapshot(tree, host, state, dpi);
        tips::sync(root, tree, host, dpi)?;
        // The enclosing tab transaction temporarily removes WS_VISIBLE from the
        // ancestors via WM_SETREDRAW. Test the requested child visibility only.
        if entering && visible_bit(tree) {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(tree));
        }
    }
    Ok(())
}

unsafe fn refresh_snapshot(hwnd: HWND, host: &TreeHost, state: &State, dpi: u32) {
    // Gesture frames modify transient geometry, never the committed tree. Do not
    // manufacture disabled footer states while a draft temporarily blocks export.
    if state.canvas.try_borrow().map_or(true, |c| {
        c.editor.draft().is_some()
            || c.drag.is_some()
            || c.selection_drag.is_some()
            || c.rotation_drag.is_some()
            || c.scale_drag.is_some()
            || c.opacity_drag.is_some()
            || c.path_drag.is_some()
            || c.callout_drag.is_some()
            || c.text_box_drag.is_some()
            || c.layer_canvas_drag.is_some()
    }) && !host.snapshot.borrow().rows.is_empty()
    {
        return;
    }
    let rows = actions::capture_tree(state);
    let enabled = if rows.is_empty() {
        [false; 3]
    } else {
        actions::footer_enabled(state)
    };
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let layout = paint::compute_layout(cr, dpi);
    let view_h = (layout.tree.bottom - layout.tree.top).max(1);
    let max_scroll = ((rows.len() as i32) * layout.row_h - view_h).max(0);
    let clamped_scroll = host.scroll.get().clamp(0, max_scroll);
    host.scroll.set(clamped_scroll);

    let Ok(mut snap) = host.snapshot.try_borrow_mut() else {
        return;
    };
    let next = Snapshot {
        rows,
        scroll: clamped_scroll,
        hover: snap.hover,
        dragging: snap.dragging.clone(),
        drop_hint: snap.drop_hint,
        enabled,
        pressed: snap.pressed,
    };
    if *snap != next {
        *snap = next;
        drop(snap);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe fn apply_scroll(hwnd: HWND, host: &TreeHost, requested: i32, dpi: u32) {
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let layout = paint::compute_layout(cr, dpi);
    let view_h = (layout.tree.bottom - layout.tree.top).max(1);
    let Ok(mut snap) = host.snapshot.try_borrow_mut() else {
        return;
    };
    let max_scroll = ((snap.rows.len() as i32) * layout.row_h - view_h).max(0);
    let clamped = requested.clamp(0, max_scroll);
    host.scroll.set(clamped);
    if snap.scroll != clamped {
        snap.scroll = clamped;
        drop(snap);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(in crate::desktop) unsafe fn tree_window(root: HWND) -> Option<HWND> {
    let tree = HWND(GetPropW(root, CACHED_TREE).0);
    (is_tree_window(tree) && IsChild(root, tree).as_bool()).then_some(tree)
}

pub(super) unsafe fn escape(owner: HWND, state: &State) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};
    if let Some(root) = super::pin_settings::window(state) {
        if let Some(tree) = tree_window(root).filter(|&h| proc::rename::active(h)) {
            proc::rename::dismiss(tree);
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(tree));
            return true;
        }
        if super::pin_node_inspector_view::escape(root) {
            return true;
        }
    }
    let capture = GetCapture();
    if is_tree_window(capture)
        && state
            .pin_settings
            .try_borrow()
            .is_ok_and(|s| s.contains_panel(capture))
    {
        let _ = ReleaseCapture();
        return true;
    }
    if capture == owner && state.canvas.borrow().layer_canvas_drag.is_some() {
        state.canvas.borrow_mut().cancel_gesture();
        let _ = ReleaseCapture();
        let _ = InvalidateRect(Some(owner), None, false);
        return true;
    }
    false
}

pub(in crate::desktop) unsafe fn is_tree_window(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && GetDlgCtrlID(hwnd) == TREE_CTRL_ID
        && GetWindowSubclass(hwnd, Some(proc::tree_proc), TREE_SUBCLASS, None).as_bool()
}

pub(in crate::desktop) unsafe fn find_ctrl(root: HWND, ctrl_id: i32) -> Option<HWND> {
    struct Target(i32, HWND);
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let t = &mut *(lp.0 as *mut Target);
        if GetDlgCtrlID(h) == t.0 {
            t.1 = h;
            return false.into();
        }
        true.into()
    }
    let mut t = Target(ctrl_id, HWND::default());
    let _ = EnumChildWindows(Some(root), Some(cb), LPARAM(&mut t as *mut _ as isize));
    (!t.1.is_invalid()).then_some(t.1)
}

// Only direct siblings can share one HDWP. Collect before starting the batch;
// a failed DeferWindowPos invalidates the batch and must not be followed by End.
pub(in crate::desktop) unsafe fn switch_custom_page(
    viewport: HWND,
    custom: Option<(HWND, RECT)>,
) -> Result<()> {
    use super::pin_node_inspector_view::NODE_CTRL_ID;
    use super::pin_settings::{TAB_LAYERS, TAB_NODE, TAB_SETTINGS};
    let tabs = [
        i32::from(TAB_SETTINGS) * 4,
        i32::from(TAB_LAYERS) * 4,
        i32::from(TAB_NODE) * 4,
    ];
    let active_custom = custom.map(|(h, _)| h);
    let mut to_hide = Vec::new();
    let mut to_show = Vec::new();
    let mut child = GetWindow(viewport, GW_CHILD).ok();
    while let Some(h) = child {
        let id = GetDlgCtrlID(h);
        if !tabs.contains(&id) && Some(h) != active_custom {
            let is_custom = id == TREE_CTRL_ID || id == NODE_CTRL_ID;
            if custom.is_some() || is_custom {
                if visible_bit(h) {
                    to_hide.push(h);
                }
            } else if !visible_bit(h) {
                to_show.push(h);
            }
        }
        child = GetWindow(h, GW_HWNDNEXT).ok();
    }
    let flags = SWP_NOACTIVATE | SWP_NOREDRAW;
    let fixed = flags | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
    let total = to_hide.len() + to_show.len() + usize::from(custom.is_some());
    if total == 0 {
        return Ok(());
    }
    let mut batch = BeginDeferWindowPos(total as i32)?;
    for h in to_hide {
        batch = DeferWindowPos(batch, h, None, 0, 0, 0, 0, fixed | SWP_HIDEWINDOW)?;
    }
    for h in to_show {
        batch = DeferWindowPos(batch, h, None, 0, 0, 0, 0, fixed | SWP_SHOWWINDOW)?;
    }
    if let Some((hwnd, r)) = custom {
        batch = DeferWindowPos(
            batch,
            hwnd,
            Some(HWND_TOP),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            flags | SWP_SHOWWINDOW,
        )?;
    }
    EndDeferWindowPos(batch)
}
