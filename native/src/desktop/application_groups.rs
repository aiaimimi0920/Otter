//! Handle group requests in the application loop; never hold mutable workspace or State borrows across window-close messages.
use super::*;
use crate::desktop::group_menu::Request;
use crate::{
    workspace::{Error as ModelError, Group},
    workspace_id::UnitId,
};
fn model(error: ModelError) -> Error {
    Error::new(
        E_INVALIDARG,
        crate::ui_text::format1("app-group-change-failed", "error", format!("{error:?}")),
    )
}
impl Application {
    pub(super) fn build_group_meta(&self) -> crate::desktop::group_menu::Meta {
        crate::desktop::group_menu::Meta {
            member_counts: self.workspace.group_member_counts(),
            ungrouped_count: self.ungrouped_pin_count(),
            solo_active: !self.current_visible_group_ids().is_empty(),
        }
    }

    pub(super) unsafe fn sync_groups(&self) {
        *self.group_catalog.borrow_mut() = self.workspace.groups().to_vec();
        let meta = self.build_group_meta();
        *self.group_meta.borrow_mut() = meta.clone();
        for document in &self.documents {
            let group = self.workspace.group_of(&document.state.unit_id);
            *document.state.group_id.borrow_mut() = group.map(|group| group.id.clone());
            let accent = group
                .and_then(|g| {
                    self.workspace
                        .groups()
                        .iter()
                        .position(|item| item.id == g.id)
                })
                .map(otter_core::group_palette::color_for_index)
                .unwrap_or(otter_core::group_palette::DEFAULT_ACCENT_RGB);
            super::super::pin_edge_hide::sync_accent(&document.state, accent);
            let hidden = group.is_some_and(|group| group.hidden);
            let was_hidden = document.state.group_hidden.replace(hidden);
            if document.state.tray.hidden_by_group.get()
                && !hidden
                && !self
                    .switch_hidden_ungrouped
                    .contains(&document.state.unit_id)
            {
                super::super::tray::restore_window_noactivate(document.window.0, &document.state);
            } else if hidden && !was_hidden {
                super::super::pin_edge_hide::clear(document.window.0, &document.state);
                document.state.canvas.borrow_mut().discard_device();
            }
            let locked = group.is_some_and(|group| group.locked);
            let changed = document.state.group_locked.replace(locked) != locked;
            if changed {
                super::super::tool_panel::refresh(document.window.0);
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                    Some(document.window.0),
                    None,
                    false,
                );
            }
        }
        self.publish_live_groups(&meta);
    }
    pub(super) unsafe fn pending_groups(&mut self, report: bool) -> Result<()> {
        if self.modals.blocked() {
            return Ok(());
        }
        self.collect_closed();
        let requests: Vec<_> = self
            .documents
            .iter()
            .filter_map(|document| {
                document
                    .state
                    .group_request
                    .borrow_mut()
                    .take()
                    .map(|request| (document.state.unit_id.clone(), request))
            })
            .collect();
        let mut synced = false;
        for (source, request) in requests {
            if self.source_window(&source).is_none() {
                continue;
            }
            let result = self.apply_group(&source, request, report);
            self.sync_groups();
            synced = true;
            if let Err(error) = result {
                if !report {
                    return Err(error);
                }
                if let Some(hwnd) = self.source_window(&source) {
                    crate::desktop::modal_message::show(
                        Some(hwnd),
                        &HSTRING::from(format!("{error}")),
                        w!("Otter"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
        if self.process_live_groups(report)? {
            self.sync_groups();
        } else if !synced {
            self.sync_live_groups();
        }
        Ok(())
    }
    pub(super) unsafe fn group_targets(&self, source: &UnitId) -> Vec<UnitId> {
        if let Some(selected) = self.chrome.selected_units() {
            if selected.len() >= 2 && selected.contains(source) {
                return selected;
            }
        }
        vec![source.clone()]
    }

    pub(super) unsafe fn create_group_for(
        &mut self,
        targets: &[UnitId],
        name: String,
        notify: bool,
    ) -> Result<()> {
        let id = super::super::document_state::new_unit_id()?;
        self.workspace
            .upsert_group(Group {
                id: id.clone(),
                name: name.clone(),
                hidden: false,
                locked: false,
            })
            .map_err(model)?;
        if let Err(error) = self.workspace.assign_group(targets, Some(&id)) {
            self.workspace.remove_group(&id);
            return Err(model(error));
        }
        if notify {
            let color = self
                .workspace
                .groups()
                .iter()
                .position(|g| g.id == id)
                .map(otter_core::group_palette::color_for_index)
                .unwrap_or(otter_core::group_palette::DEFAULT_ACCENT_RGB);
            let title = crate::ui_text::format1("group-toast-created", "name", name);
            let sub = crate::ui_text::format1("group-hud-count", "count", targets.len() as u32);
            self.notify_group_toast(color, title, sub);
        }
        Ok(())
    }

    pub(super) unsafe fn toggle_group_membership(
        &mut self,
        targets: &[UnitId],
        id: &UnitId,
    ) -> Result<()> {
        if !targets.is_empty()
            && targets.iter().all(|unit| {
                self.workspace
                    .group_of(unit)
                    .is_some_and(|group| group.id == *id)
            })
        {
            self.leave_groups(targets)
        } else {
            self.assign_targets_to_group(targets, id)
        }
    }

    pub(super) unsafe fn assign_targets_to_group(
        &mut self,
        targets: &[UnitId],
        id: &UnitId,
    ) -> Result<()> {
        if self
            .workspace
            .groups()
            .iter()
            .any(|group| group.id == *id && group.locked)
        {
            self.prepare_group_lock(targets)?;
        }
        let hidden = self
            .workspace
            .groups()
            .iter()
            .any(|group| group.id == *id && group.hidden);
        let mut newly_hidden = Vec::new();
        if hidden {
            for unit in targets {
                if let Some(document) = self.documents.iter().find(|doc| doc.state.unit_id == *unit)
                {
                    let was_hidden = super::super::tray::is_hidden(&document.state);
                    if let Err(error) = super::super::tray::groups::hide_for_group_switch(
                        document.window.0,
                        &document.state,
                    ) {
                        for prev in &newly_hidden {
                            if let Some(doc) =
                                self.documents.iter().find(|d| d.state.unit_id == *prev)
                            {
                                super::super::tray::restore_window_noactivate(
                                    doc.window.0,
                                    &doc.state,
                                );
                            }
                        }
                        return Err(error);
                    }
                    if !was_hidden {
                        newly_hidden.push(unit.clone());
                    }
                }
            }
        }
        let result = self
            .workspace
            .assign_group(targets, Some(id))
            .map_err(model);
        if result.is_err() {
            for unit in &newly_hidden {
                if let Some(doc) = self.documents.iter().find(|d| d.state.unit_id == *unit) {
                    super::super::tray::restore_window_noactivate(doc.window.0, &doc.state);
                }
            }
        }
        result
    }

    pub(super) unsafe fn show_all_groups(&mut self, notify: bool) -> Result<()> {
        self.switch_filter(Vec::new())?;
        if notify {
            self.notify_group_toast(
                otter_core::group_palette::DEFAULT_ACCENT_RGB,
                crate::ui_text::text("group-hud-all").into(),
                crate::ui_text::format1(
                    "group-hud-count",
                    "count",
                    self.visible_pin_count() as u32,
                ),
            );
        }
        Ok(())
    }

    pub(super) unsafe fn set_group_locked(&mut self, id: &UnitId, locked: bool) -> Result<()> {
        let mut group = self
            .workspace
            .groups()
            .iter()
            .find(|group| group.id == *id)
            .cloned()
            .ok_or_else(|| model(ModelError::MissingGroup))?;
        if locked {
            let members: Vec<_> = self
                .workspace
                .units()
                .iter()
                .filter(|unit| {
                    self.workspace
                        .group_of(unit)
                        .is_some_and(|group| group.id == *id)
                })
                .cloned()
                .collect();
            self.prepare_group_lock(&members)?;
        }
        group.locked = locked;
        self.workspace.upsert_group(group).map_err(model)
    }

    pub(super) unsafe fn delete_group(&mut self, id: &UnitId) -> Result<()> {
        use crate::desktop::tray_groups_flyout::GroupFilterId;
        let filtered = !self.active_group_filter.is_empty();
        let hide_ungrouped = self
            .active_group_filter
            .iter()
            .any(|item| matches!(item, GroupFilterId::Group(g) if g != id))
            && !self.active_group_filter.contains(&GroupFilterId::Ungrouped);
        let members: Vec<_> = self
            .workspace
            .units()
            .iter()
            .filter(|u| hide_ungrouped && self.workspace.group_of(u).is_some_and(|g| g.id == *id))
            .cloned()
            .collect();
        if !members.is_empty() {
            self.ungroup_targets(&members, true)?;
        }
        self.active_group_filter
            .retain(|item| !matches!(item, GroupFilterId::Group(g) if g == id));
        self.workspace.remove_group(id);
        if self.workspace.groups().is_empty() || (filtered && self.active_group_filter.is_empty()) {
            self.show_all_groups(false)?;
        }
        Ok(())
    }

    pub(super) unsafe fn delete_all_empty_groups(&mut self) -> Result<()> {
        let empty_ids: Vec<_> = self
            .workspace
            .groups()
            .iter()
            .zip(self.workspace.group_member_counts())
            .filter(|(_, count)| *count == 0)
            .map(|(group, _)| group.id.clone())
            .collect();
        for id in empty_ids {
            self.delete_group(&id)?;
        }
        Ok(())
    }

    unsafe fn apply_group(
        &mut self,
        source: &UnitId,
        request: Request,
        report: bool,
    ) -> Result<()> {
        match request {
            Request::Create(name) => {
                let targets = self.group_targets(source);
                self.create_group_for(&targets, name, report)?;
            }
            Request::Assign(id) => {
                let targets = self.group_targets(source);
                self.assign_targets_to_group(&targets, &id)?;
            }
            Request::ToggleAssign(id) => {
                let targets = self.group_targets(source);
                self.toggle_group_membership(&targets, &id)?;
            }
            Request::Solo(id) => self.solo_group_by_id(&id, report),
            Request::SoloUngrouped => self.solo_ungrouped(report),
            Request::AssignUngrouped => {
                let targets = self.group_targets(source);
                let assigned: Vec<_> = targets
                    .into_iter()
                    .filter(|unit| self.workspace.group_of(unit).is_some())
                    .collect();
                if !assigned.is_empty() {
                    self.leave_groups(&assigned)?;
                }
            }
            Request::SetHidden(id, hidden) => self.set_group_hidden(&id, hidden)?,
            Request::ShowAll => self.show_all_groups(report)?,
            Request::SetLocked(id, locked) => self.set_group_locked(&id, locked)?,
            Request::Leave(id) => {
                let leaving: Vec<_> = self
                    .group_targets(source)
                    .into_iter()
                    .filter(|unit| {
                        self.workspace
                            .group_of(unit)
                            .is_some_and(|group| group.id == id)
                    })
                    .collect();
                if !leaving.is_empty() {
                    self.leave_groups(&leaving)?;
                }
            }
            Request::Delete(id) => self.delete_group(&id)?,
            Request::DeleteAllEmpty => self.delete_all_empty_groups()?,
            Request::Rename(id, name) => {
                let mut group = self
                    .workspace
                    .groups()
                    .iter()
                    .find(|group| group.id == id)
                    .cloned()
                    .ok_or_else(|| model(ModelError::MissingGroup))?;
                group.name = name;
                self.workspace.upsert_group(group).map_err(model)?;
            }
            Request::Close(id) => {
                let members: Vec<_> = self
                    .workspace
                    .units()
                    .iter()
                    .filter(|unit| {
                        self.workspace
                            .group_of(unit)
                            .is_some_and(|group| group.id == id)
                    })
                    .cloned()
                    .collect();
                // Match existing static batch close: this explicit command skips recycling to avoid partial publication from asynchronous multi-window recycling.
                for session in &mut self.live_sessions {
                    if members.contains(session.unit_id()) && session.belongs_to(&self.workspace) {
                        session.stop();
                    }
                }
                self.retain_workspace_owners();
                for member in &members {
                    if let Some(hwnd) = self.source_window(member) {
                        SendMessageW(hwnd, WM_CLOSE, None, None);
                    }
                }
                self.collect_closed();
                // If hosts later support rejecting closure, retain surviving members and groups without unlinking them early.
                if members.iter().any(|member| self.workspace.contains(member)) {
                    return Err(Error::new(
                        E_ABORT,
                        crate::ui_text::text("app-group-windows-open"),
                    ));
                }
                self.workspace.remove_group(&id);
            }
        }
        Ok(())
    }
    unsafe fn prepare_group_lock(&self, members: &[UnitId]) -> Result<()> {
        if self
            .documents
            .iter()
            .filter(|document| members.contains(&document.state.unit_id))
            .any(|document| super::super::group_lock::editing_busy(&document.state))
        {
            return Err(Error::new(
                E_ABORT,
                crate::ui_text::text("app-group-images-busy"),
            ));
        }
        for document in self
            .documents
            .iter()
            .filter(|document| members.contains(&document.state.unit_id))
        {
            super::super::menu_transition::prepare(document.window.0, &document.state)?;
        }
        Ok(())
    }
}
