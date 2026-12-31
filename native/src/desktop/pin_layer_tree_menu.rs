//! Slim dark context menu, focus handoff, and row icon dispatch for the Godot SceneTree HWND.
//! Never holds a RefCell borrow across Win32 modal menus or action dispatches.
use super::super::{actions, paint, paint::HitPart, TreeHost};
use crate::{desktop::State, editor::scene_tree::SceneNodeId, ui_text::text as tr};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetClientRect, IsWindow, IsWindowVisible,
    MF_ENABLED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
};

pub(in crate::desktop) const MENU_DETACH_TO_PIN: u32 = 1;
pub(in crate::desktop) const MENU_COPY_TO_PIN: u32 = 2;
pub(in crate::desktop) const MENU_MERGE_LAYERS: u32 = 3;
pub(in crate::desktop) const MENU_MERGE_ALL_LAYERS: u32 = 4;
pub(in crate::desktop) const MENU_DELETE_LAYERS: u32 = 5;
pub(in crate::desktop) const MENU_UNLINK_SOURCE: u32 = 6;

pub(super) unsafe fn active_state<'a>(host: &TreeHost) -> Option<&'a State> {
    let owner = host.owner.get();
    let ptr = host.state_ptr.get();
    if owner.is_invalid() || ptr.is_null() || !IsWindow(Some(owner)).as_bool() {
        return None;
    }
    let state = &*ptr;
    state.lifetime.owns(owner).then_some(state)
}

pub(super) unsafe fn focus_tree(hwnd: HWND, host: &TreeHost) {
    // The pin handles F2 and Delete as canvas commands. Leave keyboard focus
    // on the actual tree until the user deliberately returns to the canvas.
    if active_state(host).is_some() && GetFocus() != hwnd && IsWindowVisible(hwnd).as_bool() {
        let _ = SetFocus(Some(hwnd));
    }
}

pub(super) unsafe fn ensure_right_click_row_selected(hwnd: HWND, host: &TreeHost, pt: POINT) {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let layout = paint::compute_layout(cr, dpi);
    let select_unselected =
        host.snapshot.try_borrow().ok().and_then(|snap| {
            match paint::hit_test(&layout, &snap.rows, snap.scroll, pt, dpi) {
                Some(HitPart::Row(idx) | HitPart::Expand(idx)) => snap
                    .rows
                    .get(idx)
                    .filter(|r| !r.selected)
                    .map(|r| r.id.clone()),
                _ => None,
            }
        });
    if let (Some(id), Some(state)) = (select_unselected, active_state(host)) {
        actions::select_node_modified(host.owner.get(), state, id, false, false);
    }
}

pub(super) unsafe fn show_context_menu(hwnd: HWND, host: &TreeHost, screen_pt: POINT) {
    if GetCapture() == hwnd {
        return;
    }
    let Some(state) = active_state(host) else {
        return;
    };
    let avail = actions::menu_availability(state);
    let owner = host.owner.get();
    let dialog = state.file_dialog.clone();
    let modals = state.modals.clone();
    let stamp = state.canvas.borrow().editor.document_stamp();
    let command = {
        let Some(_modal) = crate::desktop::file_dialog::Guard::begin(&dialog) else {
            return;
        };
        let _popup = modals.enter_popup(&dialog);
        menu_items(avail)
            .and_then(|items| crate::native_menu::cascade::track_slim(owner, items, screen_pt))
    };
    if IsWindow(Some(hwnd)).as_bool() {
        focus_tree(hwnd, host);
    }
    match command {
        Ok(Some(cmd))
            if IsWindow(Some(hwnd)).as_bool()
                && active_state(host).is_some_and(|s| {
                    s.lifetime.owns(owner) && stamp.matches(&s.canvas.borrow().editor)
                }) =>
        {
            execute_menu_cmd(host, cmd as u32)
        }
        Err(e) => eprintln!("native-layer-menu: {e}"),
        _ => {}
    }
}

pub(in crate::desktop) unsafe fn menu_items(
    avail: actions::ContextMenuAvailability,
) -> windows::core::Result<Vec<crate::native_menu::Item>> {
    let menu = CreatePopupMenu()?;
    let result = (|| {
        let append = |id: u32, text: &str, enabled: bool| {
            let wide = HSTRING::from(text);
            let flags = MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED };
            AppendMenuW(menu, flags, id as usize, PCWSTR(wide.as_ptr()))
        };
        append(
            MENU_DETACH_TO_PIN,
            tr("pin-layer-menu-detach"),
            avail.can_detach_to_pin,
        )?;
        append(
            MENU_COPY_TO_PIN,
            tr("pin-layer-menu-copy"),
            avail.can_copy_to_pin,
        )?;
        AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
        append(
            MENU_MERGE_LAYERS,
            tr("pin-layer-menu-merge"),
            avail.can_merge_layers,
        )?;
        append(
            MENU_MERGE_ALL_LAYERS,
            tr("pin-layer-menu-merge-all"),
            avail.can_merge_all,
        )?;
        append(
            MENU_DELETE_LAYERS,
            tr("pin-layer-menu-delete"),
            avail.can_delete_layers,
        )?;
        if avail.can_unlink {
            AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
            append(MENU_UNLINK_SOURCE, tr("pin-layer-menu-unlink"), true)?;
        }
        crate::native_menu::snapshot(menu)
    })();
    let _ = DestroyMenu(menu);
    result
}

unsafe fn execute_menu_cmd(host: &TreeHost, cmd: u32) {
    let Some(state) = active_state(host) else {
        return;
    };
    let owner = host.owner.get();
    match cmd {
        MENU_DETACH_TO_PIN => actions::extract_selected_to_new_pin(owner, state, true),
        MENU_COPY_TO_PIN => actions::extract_selected_to_new_pin(owner, state, false),
        MENU_MERGE_LAYERS => actions::enqueue_merge_selected(owner, state),
        MENU_MERGE_ALL_LAYERS => actions::enqueue_merge_all(owner, state),
        MENU_DELETE_LAYERS => actions::enqueue_delete_selected(owner, state),
        MENU_UNLINK_SOURCE => actions::enqueue_unlink_source_or_selected(owner, state),
        _ => {}
    }
}

#[test]
fn layer_menu_snapshot_is_compact_and_respects_availability() {
    for linked in [false, true] {
        let items = unsafe {
            menu_items(actions::ContextMenuAvailability {
                can_detach_to_pin: false,
                can_copy_to_pin: true,
                can_merge_layers: false,
                can_merge_all: true,
                can_delete_layers: false,
                can_unlink: linked,
            })
            .unwrap()
        };
        assert_eq!(items.len(), if linked { 8 } else { 6 });
        assert!(!items[0].enabled && items[1].enabled);
        assert_eq!((items[0].command, items[1].command), (1, 2));
        assert!(items[2].separator);
        assert!(!items[3].enabled && items[4].enabled && !items[5].enabled);
        assert_eq!(
            (items[3].command, items[4].command, items[5].command),
            (3, 4, 5)
        );
        if linked {
            assert!(items[6].separator && items[7].command == 6);
        }
    }
}

#[cfg(test)]
pub(in crate::desktop) unsafe fn dispatch_menu_command_for_test(tree: HWND, cmd: u32) {
    use super::super::TREE_SUBCLASS;
    use windows::Win32::UI::Shell::GetWindowSubclass;
    let mut ptr = 0usize;
    if GetWindowSubclass(tree, Some(super::tree_proc), TREE_SUBCLASS, Some(&mut ptr)).as_bool()
        && ptr != 0
    {
        execute_menu_cmd(&*(ptr as *const TreeHost), cmd);
    }
}

pub(super) unsafe fn handle_non_row_click(host: &TreeHost, hit: Option<HitPart>) {
    let Some(state) = active_state(host) else {
        return;
    };
    let owner = host.owner.get();
    enum Op {
        Expand(SceneNodeId),
        Eye(SceneNodeId),
        Lock(SceneNodeId),
    }
    let op = {
        let Ok(snap) = host.snapshot.try_borrow() else {
            return;
        };
        match hit {
            Some(HitPart::Expand(idx)) => snap.rows.get(idx).map(|r| Op::Expand(r.id.clone())),
            Some(HitPart::Eye(idx)) => snap.rows.get(idx).map(|r| Op::Eye(r.id.clone())),
            Some(HitPart::Lock(idx)) => snap.rows.get(idx).map(|r| Op::Lock(r.id.clone())),
            _ => None,
        }
    };
    match op {
        Some(Op::Expand(id)) => actions::toggle_expand(owner, state, &id),
        Some(Op::Eye(id)) => actions::toggle_visible(owner, state, &id),
        Some(Op::Lock(id)) => actions::toggle_lock(owner, state, &id),
        None => {}
    }
}
