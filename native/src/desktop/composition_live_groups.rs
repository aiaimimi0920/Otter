//! Live system grouping menu: the parent system menu owns HMENU, and selection delivers only a snapshot-bound single-slot request.
use super::*;
use crate::{
    workspace::{Group, Workspace},
    workspace_id::UnitId,
};
pub(in crate::desktop) const DELETE_ALL_EMPTY: usize = 0x2f10;
pub(in crate::desktop) const SOLO: usize = 0x2f20;
pub(in crate::desktop) const HIDE: usize = 0x2f30;
pub(in crate::desktop) const UNLOCK: usize = 0x2f40;
pub(in crate::desktop) const DELETE_CURRENT: usize = 0x2f50;
pub(in crate::desktop) const SHOW_ALL: usize = 0x2f60;
pub(in crate::desktop) const SOLO_UNGROUPED: usize = 0x2f70;
pub(in crate::desktop) const CREATE: usize = 0x2fd0;
pub(in crate::desktop) const RENAME: usize = 0x2fe0;
pub(in crate::desktop) const LEAVE: usize = 0x2ff0;
pub(in crate::desktop) const JOIN: usize = 0x3000;
pub(in crate::desktop) const DELETE_EMPTY: usize = 0x3800;
pub(in crate::desktop) enum Action {
    Assign(Option<UnitId>),
    Create,
    Rename(UnitId),
    Solo(UnitId),
    SoloUngrouped,
    Hide(UnitId),
    Unlock(UnitId),
    Delete(UnitId),
    DeleteAllEmpty,
    ShowAll,
}
#[path = "composition_live_groups_menu.rs"]
mod menu;
pub(super) use menu::menu_item;

#[derive(Clone, PartialEq)]
pub(super) struct View {
    pub(super) groups: Vec<Group>,
    pub(super) member_counts: Vec<usize>,
    pub(super) ungrouped_count: usize,
    pub(super) solo_active: bool,
    pub(super) current: Option<UnitId>,
}
pub(super) struct Control {
    pub(super) menu: Option<HMENU>,
    pub(super) view: Option<View>,
    pub(super) request: Option<Request>,
    pub(super) ungrouped_count: usize,
    pub(super) new_group_chord: Option<crate::shortcut_policy::Chord>,
}
impl Default for Control {
    fn default() -> Self {
        Self {
            menu: None,
            view: None,
            request: None,
            ungrouped_count: 0,
            new_group_chord: crate::shortcut_policy::Policy::default().chord("pin.group-new"),
        }
    }
}
pub(in crate::desktop) struct Request {
    view: View,
    pub action: Action,
}
impl Request {
    pub fn name(&self) -> Option<String> {
        match &self.action {
            Action::Create => Some(otter_core::group_palette::next_default_name(
                crate::ui_text::text("workspace-group-default-prefix"),
                self.view.groups.iter().map(|group| group.name.as_str()),
            )),
            Action::Rename(id) => self
                .view
                .groups
                .iter()
                .find(|group| &group.id == id)
                .map(|group| group.name.clone()),
            _ => None,
        }
    }
    pub fn matches(&self, workspace: &Workspace, unit: &UnitId) -> bool {
        self.view.groups == workspace.groups()
            && self.view.current.as_ref() == workspace.group_of(unit).map(|group| &group.id)
    }
}

pub(super) unsafe fn install(hwnd: HWND) -> Result<HMENU> {
    let menu = CreatePopupMenu()?;
    if let Err(error) = AppendMenuW(
        GetSystemMenu(hwnd, false),
        MF_POPUP,
        menu.0 as usize,
        &windows::core::HSTRING::from(crate::ui_text::text("integration-groups")),
    ) {
        let _ = DestroyMenu(menu);
        return Err(error);
    }
    Ok(menu)
}
pub(super) fn handles(command: usize) -> bool {
    [
        CREATE,
        RENAME,
        LEAVE,
        SOLO,
        SOLO_UNGROUPED,
        HIDE,
        UNLOCK,
        DELETE_CURRENT,
        SHOW_ALL,
        DELETE_ALL_EMPTY,
    ]
    .contains(&command)
        || (JOIN..JOIN + crate::workspace::MAX_UNITS * 16).contains(&command)
        || (DELETE_EMPTY..DELETE_EMPTY + crate::workspace::MAX_UNITS * 16).contains(&command)
}
pub(super) fn queue(state: &State, command: usize) {
    let mut control = state.groups.borrow_mut();
    if control.request.is_some() {
        return;
    }
    let Some(view) = control.view.as_ref() else {
        return;
    };
    let action = match command {
        CREATE => Action::Create,
        SHOW_ALL => Action::ShowAll,
        DELETE_ALL_EMPTY => Action::DeleteAllEmpty,
        RENAME => {
            let Some(id) = view.current.clone() else {
                return;
            };
            Action::Rename(id)
        }
        SOLO => {
            let Some(id) = view.current.clone() else {
                return;
            };
            Action::Solo(id)
        }
        SOLO_UNGROUPED => Action::SoloUngrouped,
        HIDE => {
            let Some(id) = view.current.clone() else {
                return;
            };
            Action::Hide(id)
        }
        UNLOCK => {
            let Some(id) = view.current.clone() else {
                return;
            };
            Action::Unlock(id)
        }
        DELETE_CURRENT => {
            let Some(id) = view.current.clone() else {
                return;
            };
            Action::Delete(id)
        }
        LEAVE => {
            if view.current.is_none() {
                return;
            }
            Action::Assign(None)
        }
        c if (DELETE_EMPTY..DELETE_EMPTY + crate::workspace::MAX_UNITS * 16).contains(&c) => {
            let Some(group) = view.groups.get((c - DELETE_EMPTY) / 16) else {
                return;
            };
            Action::Delete(group.id.clone())
        }
        c => {
            let Some(group) = view.groups.get((c - JOIN) / 16) else {
                return;
            };
            // Only the application knows the full mixed selection.
            Action::Assign(Some(group.id.clone()))
        }
    };
    control.request = Some(Request {
        view: view.clone(),
        action,
    });
}
impl LiveWindow {
    pub(in crate::desktop) fn group_dialog_owner(&self) -> Option<HWND> {
        self.is_alive().then_some(self.hwnd)
    }
    pub(in crate::desktop) fn group_input_blocked(&self) -> bool {
        self.state.group_locked.get() || self.state.group_hidden.get()
    }
    pub(in crate::desktop) fn take_group_request(&self) -> Option<Request> {
        self.state.groups.borrow_mut().request.take()
    }
    pub(in crate::desktop) fn sync_edge_prefs(
        &self,
        prefs: otter_core::wave2_prefs::EdgeHidePrefs,
    ) {
        if self.is_alive() {
            unsafe {
                self.state.pin.edge_hide.sync_prefs(self.hwnd, prefs);
            }
        }
    }
    pub(in crate::desktop) fn set_switch_hidden(&self, hidden: bool) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe {
            if hidden {
                let vis = IsWindowVisible(self.hwnd).as_bool()
                    || self.state.pin.edge_hide.collapsed()
                    || (self.state.group_hidden.get() && self.state.group_was_visible.get());
                if !vis {
                    return false;
                }
                local::drag::cancel(self.hwnd, &self.state);
                self.state.pin.board.cancel_pointer(self.hwnd);
                self.state.input.borrow_mut().cancel();
                self.state.pin.edge_hide.hide_for_group(self.hwnd);
                self.state.sync_watch_halo(self.hwnd);
                true
            } else {
                if !self.state.group_hidden.get() {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.state.sync_watch_halo(self.hwnd);
                }
                true
            }
        }
    }
    pub(in crate::desktop) fn sync_group_menu_extras(
        &self,
        ungrouped_count: usize,
        new_group_chord: Option<crate::shortcut_policy::Chord>,
    ) {
        let mut control = self.state.groups.borrow_mut();
        control.ungrouped_count = ungrouped_count;
        control.new_group_chord = new_group_chord;
    }
    #[cfg(test)]
    pub(in crate::desktop) fn sync_groups(
        &self,
        workspace: &Workspace,
        solo_active: bool,
    ) -> Result<()> {
        self.sync_group_view(
            workspace,
            solo_active,
            &workspace.group_member_counts(),
            false,
        )
    }
    pub(in crate::desktop) fn sync_group_view(
        &self,
        workspace: &Workspace,
        solo_active: bool,
        member_counts: &[usize],
        filtered_out: bool,
    ) -> Result<()> {
        if !self.is_alive() {
            return Ok(());
        }
        let group = workspace.group_of(&self.unit_id);
        let accent = group
            .and_then(|g| workspace.groups().iter().position(|item| item.id == g.id))
            .map(otter_core::group_palette::color_for_index);
        unsafe {
            self.state
                .pin
                .edge_hide
                .sync_accent(accent.unwrap_or(otter_core::group_palette::DEFAULT_ACCENT_RGB));
        }
        let locked = group.is_some_and(|group| group.locked);
        if self.state.group_locked.replace(locked) != locked && locked {
            unsafe {
                local::drag::cancel(self.hwnd, &self.state);
                self.state.pin.board.cancel_pointer(self.hwnd);
            }
            self.state.input.borrow_mut().cancel();
        }
        let hidden = group.is_some_and(|group| group.hidden);
        if self.state.group_hidden.replace(hidden) != hidden {
            if hidden {
                unsafe {
                    local::drag::cancel(self.hwnd, &self.state);
                    self.state.pin.board.cancel_pointer(self.hwnd);
                }
                self.state.input.borrow_mut().cancel();
            }
            unsafe {
                if hidden {
                    let vis = IsWindowVisible(self.hwnd).as_bool()
                        || self.state.pin.edge_hide.collapsed();
                    self.state.group_was_visible.set(vis);
                    self.state.pin.edge_hide.hide_for_group(self.hwnd);
                } else if self.state.group_was_visible.replace(false) && !filtered_out {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
            self.state.sync_watch_halo(self.hwnd);
        }
        unsafe {
            wheel::sync(self.hwnd, &self.state);
        }
        let mut control = self.state.groups.borrow_mut();
        let ungrouped_count = control.ungrouped_count;
        if control.view.as_ref().is_some_and(|view| {
            view.groups == workspace.groups()
                && view.member_counts == member_counts
                && view.ungrouped_count == ungrouped_count
                && view.solo_active == solo_active
                && view.current.as_ref() == group.map(|group| &group.id)
        }) {
            return Ok(());
        }
        let view = View {
            groups: workspace.groups().to_vec(),
            member_counts: member_counts.to_vec(),
            ungrouped_count,
            solo_active,
            current: group.map(|group| group.id.clone()),
        };
        // Old commands are also disabled on update failure, preventing partial menus from becoming misaligned with old arrays.
        control.view = None;
        let menu = control
            .menu
            .ok_or_else(|| Error::new(E_FAIL, "Live group menu unavailable"))?;
        unsafe {
            while GetMenuItemCount(Some(menu)) > 0 {
                DeleteMenu(menu, 0, MF_BYPOSITION)?;
            }
            AppendMenuW(
                menu,
                MF_STRING,
                CREATE,
                &windows::core::HSTRING::from(crate::ui_text::text("integration-create-group")),
            )?;
            for (index, group) in view.groups.iter().enumerate() {
                let label = windows::core::HSTRING::from(group.name.replace('&', "&&"));
                AppendMenuW(
                    menu,
                    MF_STRING
                        | if view.current.as_ref() == Some(&group.id) {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        },
                    JOIN + index * 16,
                    &label,
                )?;
            }
            AppendMenuW(
                menu,
                MF_STRING
                    | if view.current.is_some() {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
                LEAVE,
                &windows::core::HSTRING::from(crate::ui_text::text(
                    "integration-remove-from-group",
                )),
            )?;
            AppendMenuW(
                menu,
                MF_STRING
                    | if view.current.is_some() {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
                RENAME,
                &windows::core::HSTRING::from(crate::ui_text::text("integration-rename-group")),
            )?;
        }
        control.view = Some(view);
        Ok(())
    }
}
