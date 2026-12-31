//! Group menus produce bounded requests only; application loops own workspace changes/member-window destruction.
use super::State;
use crate::workspace_id::UnitId;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, IsWindow, PostMessageW, HMENU, MF_CHECKED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, WM_NULL,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetMenuItemCount, GetMenuItemID, GetMenuState, GetSubMenu,
    MF_BYCOMMAND, MF_GRAYED, WINDOW_EX_STYLE, WS_OVERLAPPED,
};
pub(super) const CREATE: usize = 0x1052;
pub(super) const LEAVE: usize = 0x1053;
pub(super) const DELETE: usize = 0x1054;
pub(super) const CLOSE: usize = 0x1055;
pub(super) const RENAME: usize = 0x1056;
pub(super) const LOCK: usize = 0x1057;
pub(super) const HIDE: usize = 0x1058;
pub(super) const SOLO: usize = 0x1059;
pub(super) const SHOW_ALL: usize = 0x21fb;
pub(super) const DELETE_ALL_EMPTY: usize = 0x21fc;
pub(super) const ASSIGN_UNGROUPED: usize = 0x21fe;
pub(super) const SOLO_UNGROUPED: usize = 0x21ff;
pub(super) const SHOW_BASE: usize = 0x5100;
pub(super) const JOIN_BASE: usize = 0x5000;
#[path = "group_catalog_menu.rs"]
pub(super) mod catalog;

/// Shared lightweight metadata synced alongside `group_catalog` so pin and tray menus can
/// display member counts, expose manual empty-group cleanup, and restore solo-filtered views.
#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::desktop) struct Meta {
    pub member_counts: Vec<usize>,
    pub ungrouped_count: usize,
    pub solo_active: bool,
}

impl Meta {
    pub(in crate::desktop) fn count(&self, index: usize) -> usize {
        self.member_counts.get(index).copied().unwrap_or(0)
    }
}

pub(super) fn current_accent(state: &State) -> Option<u32> {
    let current = state.group_id.borrow();
    let id = current.as_ref()?;
    state
        .group_catalog
        .borrow()
        .iter()
        .position(|group| &group.id == id)
        .map(otter_core::group_palette::color_for_index)
}

pub(super) enum Request {
    Create(String),
    #[allow(dead_code)]
    Assign(UnitId),
    AssignUngrouped,
    ToggleAssign(UnitId),
    Leave(UnitId),
    Solo(UnitId),
    SoloUngrouped,
    Delete(UnitId),
    DeleteAllEmpty,
    Close(UnitId),
    Rename(UnitId, String),
    SetLocked(UnitId, bool),
    SetHidden(UnitId, bool),
    ShowAll,
}
pub(super) fn handles(command: usize) -> bool {
    (CREATE..=SOLO).contains(&command)
        || matches!(
            command,
            SHOW_ALL | DELETE_ALL_EMPTY | ASSIGN_UNGROUPED | SOLO_UNGROUPED
        )
        || catalog::handles(command)
        || (JOIN_BASE..JOIN_BASE + crate::workspace::MAX_UNITS).contains(&command)
        || (SHOW_BASE..SHOW_BASE + crate::workspace::MAX_UNITS).contains(&command)
}
pub(super) unsafe fn queue(hwnd: HWND, state: &State, request: Request) -> Result<()> {
    if state.file_dialog.get() || state.group_request.borrow().is_some() {
        return Ok(());
    }
    *state.group_request.borrow_mut() = Some(request);
    if let Err(error) = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) {
        state.group_request.borrow_mut().take();
        return Err(error);
    }
    Ok(())
}
pub(super) unsafe fn execute(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    if state.file_dialog.get() || state.group_request.borrow().is_some() {
        return Ok(());
    }
    if catalog::handles(command) {
        return catalog::execute(hwnd, state, command);
    }
    let request = match command {
        SHOW_ALL => Request::ShowAll,
        DELETE_ALL_EMPTY => Request::DeleteAllEmpty,
        ASSIGN_UNGROUPED => {
            if state.group_id.borrow().is_none() {
                return Ok(());
            }
            Request::AssignUngrouped
        }
        SOLO_UNGROUPED => Request::SoloUngrouped,
        SOLO => {
            let Some(id) = state.group_id.borrow().clone() else {
                return Ok(());
            };
            Request::Solo(id)
        }
        HIDE => {
            let Some(id) = state.group_id.borrow().clone() else {
                return Ok(());
            };
            Request::SetHidden(id, true)
        }
        command if (SHOW_BASE..SHOW_BASE + crate::workspace::MAX_UNITS).contains(&command) => {
            let Some(id) = state
                .group_catalog
                .borrow()
                .get(command - SHOW_BASE)
                .map(|group| group.id.clone())
            else {
                return Ok(());
            };
            Request::SetHidden(id, false)
        }
        LOCK => {
            let Some(id) = state.group_id.borrow().clone() else {
                return Ok(());
            };
            Request::SetLocked(id, !state.group_locked.get())
        }
        CREATE => {
            // Instant zero-modal creation: pick the smallest unused default group name.
            let name = {
                let groups = state.group_catalog.borrow();
                otter_core::group_palette::next_default_name(
                    crate::ui_text::text("workspace-group-default-prefix"),
                    groups.iter().map(|group| group.name.as_str()),
                )
            };
            Request::Create(name)
        }
        RENAME => {
            let current = state.group_id.borrow().clone();
            let Some(old_name) = state
                .group_catalog
                .borrow()
                .iter()
                .find(|group| Some(&group.id) == current.as_ref())
                .map(|group| group.name.clone())
            else {
                return Ok(());
            };
            let value = {
                let Some(_guard) = super::file_dialog::Guard::begin(&state.file_dialog) else {
                    return Ok(());
                };
                super::shape_dialog::show_group_name(hwnd, old_name)
            };
            let Some(value) = value else {
                return Ok(());
            };
            if !IsWindow(Some(hwnd)).as_bool() || *state.group_id.borrow() != current {
                return Ok(());
            }
            Request::Rename(current.unwrap(), value)
        }
        LEAVE | DELETE | CLOSE => {
            let Some(id) = state.group_id.borrow().clone() else {
                return Ok(());
            };
            match command {
                LEAVE => Request::Leave(id),
                DELETE => Request::Delete(id),
                _ => Request::Close(id),
            }
        }
        command if command >= JOIN_BASE => {
            let Some(id) = state
                .group_catalog
                .borrow()
                .get(command - JOIN_BASE)
                .map(|group| group.id.clone())
            else {
                return Ok(());
            };
            Request::ToggleAssign(id)
        }
        _ => return Ok(()),
    };
    queue(hwnd, state, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_wakeup_clears_request_and_modal_entry_is_ignored() {
        let state = State::new(None, false).unwrap();
        unsafe {
            assert!(queue(
                HWND(-2isize as *mut _),
                &state,
                Request::Create("组".into())
            )
            .is_err());
            assert!(state.group_request.borrow().is_none());
            state.file_dialog.set(true);
            queue(HWND::default(), &state, Request::Create("组".into())).unwrap();
            assert!(state.group_request.borrow().is_none());
        }
    }
    #[test]
    fn instant_create_skips_modal_and_toggle_join_queues_toggle_assign() {
        use crate::workspace::Group;
        let state = State::new(None, true).unwrap();
        let g1 = Group {
            id: UnitId::parse("g1").unwrap(),
            name: format!(
                "{} 1",
                crate::ui_text::text("workspace-group-default-prefix")
            ),
            hidden: false,
            locked: false,
        };
        *state.group_catalog.borrow_mut() = vec![g1.clone()];
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("group-test"),
                WS_OVERLAPPED,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            execute(hwnd, &state, CREATE).unwrap();
            let req = state.group_request.borrow_mut().take();
            assert!(matches!(
                req,
                Some(Request::Create(ref name))
                    if name == &format!("{} 2", crate::ui_text::text("workspace-group-default-prefix"))
            ));
            assert!(!state.file_dialog.get());
            execute(hwnd, &state, JOIN_BASE).unwrap();
            let req = state.group_request.borrow_mut().take();
            assert!(matches!(req, Some(Request::ToggleAssign(ref id)) if *id == g1.id));
            let _ = DestroyWindow(hwnd);
        }
    }
}
