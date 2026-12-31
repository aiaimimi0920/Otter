//! Application-side snapshot capture, preview-vs-apply desktop multi-group switching,
//! in-place rename, staged deletion, and deferred pin focus for the tray pin-groups flyout.
use super::*;
use crate::{
    desktop::{
        pin_edge_hide, tray,
        tray_groups_flyout::{
            DeferredGroupAction, GroupAction, GroupFilterId, GroupOutcome, GroupSnapshot, GroupTab,
            PinCard,
        },
    },
    image_thumbnail::Thumbnail,
    workspace_id::UnitId,
};
use otter_core::{
    group_palette::{color_for_index, UNGROUPED_ACCENT_RGB},
    group_switch_model::next_target_with_ungrouped,
};
use std::{cell::Cell, collections::HashMap};

/// A single undo slot lives only for this tray tracking loop. Never rebuild group
/// membership from displayed thumbnails: locked/hidden/offline units are not all visible.
#[derive(Default)]
pub(super) struct GroupSession {
    thumbs: HashMap<UnitId, Thumbnail>,
    pending: Option<UnitId>,
}
impl GroupSession {
    pub(super) unsafe fn finish(self, app: &mut Application) -> Result<()> {
        if let Some(id) = self.pending {
            app.delete_group(&id)?;
            app.sync_groups();
            app.sync_workspace_chrome(true);
        }
        Ok(())
    }
    pub(super) unsafe fn step(
        &mut self,
        app: &mut Application,
        flag: &Cell<bool>,
        action: Option<GroupAction>,
    ) -> GroupOutcome {
        // An explicit next mutation commits the previous deletion. Hovering away,
        // scrolling, and changing a preview do not expire the user's undo slot.
        if matches!(action, Some(GroupAction::UndoDelete)) {
            self.pending = None;
        } else if action.is_some() && !matches!(action, Some(GroupAction::FocusPin(_))) {
            if let Some(id) = self.pending.take() {
                app.step_group_flyout(flag, &mut self.thumbs, Some(GroupAction::DeleteGroup(id)));
            }
        }
        let sync_preview = action.is_none();
        match action {
            Some(GroupAction::DeleteGroup(id)) => self.pending = Some(id),
            None | Some(GroupAction::UndoDelete) => {}
            other => return app.step_group_flyout(flag, &mut self.thumbs, other),
        }
        let mut snapshot = app.capture_group_flyout(&mut self.thumbs);
        if let Some(id) = &self.pending {
            if let Some(index) = snapshot
                .groups
                .iter()
                .position(|g| g.id.custom_id() == Some(id))
            {
                let removed = snapshot.groups.remove(index);
                snapshot.deleted = Some(removed.name);
                snapshot
                    .desktop_active
                    .retain(|g| g.custom_id() != Some(id));
                snapshot.groups[0].count += removed.count;
                for pin in snapshot
                    .pins
                    .iter_mut()
                    .filter(|p| p.group_id.as_ref() == Some(id))
                {
                    pin.group_id = None;
                    pin.group_color = Some(UNGROUPED_ACCENT_RGB);
                }
            }
        }
        GroupOutcome::Refresh {
            snapshot,
            sync_preview,
        }
    }
}

struct FlagSuspend<'a>(&'a Cell<bool>);
impl Drop for FlagSuspend<'_> {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

impl Application {
    pub(super) unsafe fn capture_group_flyout(
        &self,
        thumbs: &mut HashMap<UnitId, Thumbnail>,
    ) -> GroupSnapshot {
        let raw_groups = self.workspace.groups();
        let desktop_active = self.current_visible_group_ids();

        let mut pins = Vec::new();
        for doc in &self.documents {
            if !doc.is_alive() {
                continue;
            }
            let (pinned, dims, thumb) = {
                let canvas = doc.state.canvas.borrow();
                if !canvas.pinned {
                    continue;
                }
                let display = doc.state.resolved_display.borrow();
                let img = display.as_ref().map(|f| &f.image).or(canvas.image.as_ref());
                let dims = img.map(|i| (i.width, i.height)).unwrap_or_else(|| {
                    let mut rc = RECT::default();
                    if GetWindowRect(doc.window.0, &mut rc).is_ok() {
                        (
                            (rc.right - rc.left).max(0) as u32,
                            (rc.bottom - rc.top).max(0) as u32,
                        )
                    } else {
                        (0, 0)
                    }
                });
                let cached = thumbs.get(&doc.state.unit_id).cloned().or_else(|| {
                    let t = Thumbnail::from_image(img?).ok()?;
                    thumbs.insert(doc.state.unit_id.clone(), t.clone());
                    Some(t)
                });
                (true, dims, cached)
            };
            if !pinned {
                continue;
            }
            let (group_id, group_color) = self.pin_group_tag(&doc.state.unit_id);
            pins.push(PinCard {
                unit_id: doc.state.unit_id.clone(),
                group_id,
                group_color,
                width: dims.0,
                height: dims.1,
                is_live: false,
                thumb,
            });
        }
        for session in &self.live_sessions {
            if !session.is_alive() || !session.belongs_to(&self.workspace) {
                continue;
            }
            let unit_id = session.unit_id().clone();
            let dims = session
                .group_dialog_owner()
                .and_then(|h| {
                    let mut rc = RECT::default();
                    GetWindowRect(h, &mut rc).ok().map(|()| {
                        (
                            (rc.right - rc.left).max(0) as u32,
                            (rc.bottom - rc.top).max(0) as u32,
                        )
                    })
                })
                .unwrap_or((0, 0));
            let (group_id, group_color) = self.pin_group_tag(&unit_id);
            pins.push(PinCard {
                unit_id,
                group_id,
                group_color,
                width: dims.0,
                height: dims.1,
                is_live: true,
                thumb: None,
            });
        }

        let ungrouped_count = pins.iter().filter(|pin| pin.group_id.is_none()).count();
        let mut groups = Vec::with_capacity(raw_groups.len() + 1);
        groups.push(GroupTab {
            id: GroupFilterId::Ungrouped,
            name: crate::ui_text::text("workspace-group-ungrouped").into(),
            color: UNGROUPED_ACCENT_RGB,
            count: ungrouped_count,
        });
        for (idx, group) in raw_groups.iter().enumerate() {
            let count = pins
                .iter()
                .filter(|pin| pin.group_id.as_ref() == Some(&group.id))
                .count();
            groups.push(GroupTab {
                id: GroupFilterId::Group(group.id.clone()),
                name: group.name.clone(),
                color: color_for_index(idx),
                count,
            });
        }

        GroupSnapshot {
            groups,
            deleted: None,
            desktop_active,
            pins,
        }
    }

    fn pin_group_tag(&self, unit: &UnitId) -> (Option<UnitId>, Option<u32>) {
        let Some(group) = self.workspace.group_of(unit) else {
            return (None, Some(UNGROUPED_ACCENT_RGB));
        };
        let color = self
            .workspace
            .groups()
            .iter()
            .position(|g| g.id == group.id)
            .map(color_for_index);
        (Some(group.id.clone()), color)
    }

    pub(super) unsafe fn step_group_flyout(
        &mut self,
        flag: &Cell<bool>,
        thumbs: &mut HashMap<UnitId, Thumbnail>,
        action: Option<GroupAction>,
    ) -> GroupOutcome {
        let Some(action) = action else {
            return GroupOutcome::Refresh {
                snapshot: self.capture_group_flyout(thumbs),
                sync_preview: true,
            };
        };
        if let GroupAction::FocusPin(unit) = action {
            return GroupOutcome::Defer(DeferredGroupAction::FocusPin(unit));
        }
        flag.set(false);
        let _guard = FlagSuspend(flag);
        let sync_preview = match action {
            GroupAction::ApplyVisibleGroups(ids) => {
                self.apply_visible_groups(&ids);
                self.sync_workspace_chrome(true);
                true
            }
            GroupAction::CycleDesktop => {
                let next = next_target_with_ungrouped(
                    self.workspace.groups().len(),
                    self.ungrouped_pin_count() > 0,
                    self.current_switch_target(),
                );
                self.apply_switch_target(next, false);
                self.sync_workspace_chrome(true);
                true
            }
            GroupAction::RenameGroup { id, name } => {
                let trimmed = name.trim();
                if !trimmed.is_empty()
                    && trimmed.len() <= 256
                    && !trimmed.chars().any(char::is_control)
                {
                    if let Some(mut group) =
                        self.workspace.groups().iter().find(|g| g.id == id).cloned()
                    {
                        group.name = trimmed.to_owned();
                        let _ = self.workspace.upsert_group(group);
                        self.sync_groups();
                    }
                }
                false
            }
            GroupAction::RemovePin { unit, group } => {
                if self
                    .workspace
                    .group_of(&unit)
                    .is_some_and(|assigned| assigned.id == group)
                {
                    if let Err(error) = self.leave_groups(std::slice::from_ref(&unit)) {
                        eprintln!("native-group-remove-pin: {error}");
                    }
                    self.sync_groups();
                    self.sync_workspace_chrome(true);
                }
                false
            }
            GroupAction::DeleteGroup(id) => {
                if let Err(error) = self.delete_group(&id) {
                    eprintln!("native-delete-group: {error}");
                }
                self.sync_groups();
                self.sync_workspace_chrome(true);
                false
            }
            GroupAction::UndoDelete => false,
            GroupAction::FocusPin(_) => unreachable!(),
        };
        GroupOutcome::Refresh {
            snapshot: self.capture_group_flyout(thumbs),
            sync_preview,
        }
    }

    pub(super) unsafe fn finish_group_flyout_action(
        &mut self,
        _fallback_hwnd: HWND,
        action: DeferredGroupAction,
    ) -> Result<()> {
        match action {
            DeferredGroupAction::FocusPin(unit) => {
                if let Some(gid) = self
                    .workspace
                    .group_of(&unit)
                    .filter(|g| g.hidden)
                    .map(|g| g.id.clone())
                {
                    self.set_group_hidden(&gid, false)?;
                    let filter = GroupFilterId::Group(gid);
                    if !self.active_group_filter.is_empty()
                        && !self.active_group_filter.contains(&filter)
                    {
                        self.active_group_filter.push(filter);
                    }
                }
                self.switch_hidden_ungrouped.retain(|id| id != &unit);
                if let Some(doc) = self
                    .documents
                    .iter()
                    .find(|d| d.state.unit_id == unit && d.is_alive())
                {
                    if pin_edge_hide::docked(&doc.state) {
                        pin_edge_hide::clear(doc.window.0, &doc.state);
                    }
                    if tray::is_hidden(&doc.state) {
                        tray::restore_window(doc.window.0, &doc.state);
                    } else {
                        let _ = ShowWindow(doc.window.0, SW_SHOWNOACTIVATE);
                    }
                    let _ = SetWindowPos(
                        doc.window.0,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE,
                    );
                    let _ = SetForegroundWindow(doc.window.0);
                } else if let Some(session) = self
                    .live_sessions
                    .iter()
                    .find(|s| s.unit_id() == &unit && s.is_alive())
                {
                    session.set_switch_hidden(false);
                    if let Some(hwnd) = session.group_dialog_owner() {
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                self.sync_groups();
                self.sync_workspace_chrome(true);
            }
        }
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "application_tray_groups_tests.rs"]
mod tests;
