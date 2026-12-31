//! Keyboard selection follows the visible preorder. The editor, not the
//! viewport, owns the primary node, range anchor and collapsed state.
use super::{actions, menu, paint, rename, TreeHost};
use crate::editor::scene_tree::{FlatSceneRow, SceneNodeId};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, IsWindowVisible, SendMessageW, WM_KEYDOWN,
};

enum Navigation {
    Select(SceneNodeId),
    Toggle(SceneNodeId),
    Rename(u64, String),
}

fn target(rows: &[FlatSceneRow], key: VIRTUAL_KEY) -> Option<Navigation> {
    let Some(index) = rows.iter().position(|r| r.primary_selected) else {
        return matches!(key, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT)
            .then_some(Navigation::Select(SceneNodeId::Root));
    };
    let row = &rows[index];
    let select = |i: usize| rows.get(i).map(|r| Navigation::Select(r.id.clone()));
    match key {
        VK_UP => select(index.saturating_sub(1)),
        VK_DOWN => select((index + 1).min(rows.len() - 1)),
        VK_LEFT if row.has_children && row.expanded => Some(Navigation::Toggle(row.id.clone())),
        VK_LEFT => row.parent.clone().map(Navigation::Select),
        VK_RIGHT if row.has_children && !row.expanded => Some(Navigation::Toggle(row.id.clone())),
        VK_RIGHT if row.has_children => select(index + 1),
        VK_F2 if !row.effective_locked => match &row.id {
            SceneNodeId::Layer(id) => Some(Navigation::Rename(*id, row.label.clone())),
            _ => None,
        },
        _ => None,
    }
}

pub(super) unsafe fn reveal(hwnd: HWND, host: &TreeHost) -> Option<RECT> {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cr = RECT::default();
    GetClientRect(hwnd, &mut cr).ok()?;
    let layout = paint::compute_layout(cr, dpi);
    let view = layout.tree.bottom - layout.tree.top;
    if view < layout.row_h {
        return None;
    }
    let (index, count) = {
        let snap = host.snapshot.try_borrow().ok()?;
        (
            snap.rows.iter().position(|r| r.primary_selected)?,
            snap.rows.len(),
        )
    };
    let start = index as i32 * layout.row_h;
    let scroll = host.scroll.get().clamp(start + layout.row_h - view, start);
    super::super::apply_scroll(hwnd, host, scroll, dpi);
    let top = layout.tree.top + start - host.scroll.get();
    let right = paint::layout::scrollbar_metrics(&layout, count, scroll, dpi)
        .map_or(layout.tree.right, |(track, ..)| track.left);
    let rr = RECT {
        top,
        bottom: top + layout.row_h - paint::px(2, dpi),
        right,
        ..layout.tree
    };
    let snap = host.snapshot.try_borrow().ok()?;
    Some(paint::layout::label_rect(rr, snap.rows.get(index)?, dpi))
}

pub(super) unsafe fn dispatch(hwnd: HWND, host: &TreeHost, wp: WPARAM, lp: LPARAM) -> bool {
    if GetFocus() != hwnd || !IsWindowVisible(hwnd).as_bool() || GetKeyState(VK_MENU.0.into()) < 0 {
        return false;
    }
    let Some(state) = menu::active_state(host) else {
        return false;
    };
    if !state
        .pin_settings
        .try_borrow()
        .is_ok_and(|s| s.is_layers_open())
    {
        return false;
    }
    let key = VIRTUAL_KEY(wp.0 as u16);
    let owner = host.owner.get();
    if GetKeyState(VK_CONTROL.0.into()) < 0 {
        // Preserve pin history shortcuts when the tree (not a text edit) owns focus.
        if wp.0 == b'Z' as usize || wp.0 == b'Y' as usize {
            SendMessageW(owner, WM_KEYDOWN, Some(wp), Some(lp));
            return true;
        }
        return false;
    }
    if !matches!(
        key,
        VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_DELETE | VK_F2
    ) {
        return false;
    }
    if !GetCapture().is_invalid() || matches!(key, VK_DELETE | VK_F2) && lp.0 & (1 << 30) != 0 {
        return true;
    }
    if key == VK_DELETE {
        actions::activate(owner, state, paint::layout::Action::Delete);
        return true;
    }
    let next = host
        .snapshot
        .try_borrow()
        .ok()
        .and_then(|s| target(&s.rows, key));
    match next {
        Some(Navigation::Select(node)) => {
            let shift = GetKeyState(VK_SHIFT.0.into()) < 0;
            actions::select_node_modified(owner, state, node, false, shift);
            let _ = reveal(hwnd, host);
        }
        Some(Navigation::Toggle(node)) => {
            actions::toggle_expand(owner, state, &node);
            let _ = reveal(hwnd, host);
        }
        Some(Navigation::Rename(id, name)) if actions::can_rename(state, id) => {
            if let Some(rect) = reveal(hwnd, host) {
                let stamp = state.canvas.borrow().editor.document_stamp();
                if let Err(e) = rename::begin(hwnd, id, name, rect, stamp) {
                    eprintln!("native-layer-rename: {e}");
                }
            }
        }
        _ => {}
    }
    true
}
