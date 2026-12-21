//! Non-activating pin group fast-switch command handler (wired from global hotkey `Ctrl+\``)
//! with bottom-right corner toast feedback matching Otter's native notification cards.
use super::*;
use crate::desktop::{
    silent_capture_toast::{self, Action as ToastAction, Tone as ToastTone},
    tray,
    tray_groups_flyout::GroupFilterId,
};
use otter_core::group_switch_model::{
    detect_current, hud_slots_with_ungrouped, next_target_with_ungrouped, SwitchTarget,
};

pub(in crate::desktop) const COMMAND_NEXT: usize = 0x21fa;
pub(in crate::desktop) const COMMAND_SHOW_ALL: usize = 0x21fd;

impl Application {
    pub(super) fn ungrouped_pin_count(&self) -> usize {
        let static_count = self
            .documents
            .iter()
            .filter(|d| {
                let alive = unsafe { d.is_alive() };
                alive
                    && d.state.canvas.borrow().pinned
                    && self.workspace.group_of(&d.state.unit_id).is_none()
            })
            .count();
        let live_count = self
            .live_sessions
            .iter()
            .filter(|s| {
                s.is_alive()
                    && s.belongs_to(&self.workspace)
                    && self.workspace.group_of(s.unit_id()).is_none()
            })
            .count();
        static_count + live_count
    }

    pub(super) fn current_visible_group_ids(&self) -> Vec<GroupFilterId> {
        let groups = self.workspace.groups();
        if !self.active_group_filter.is_empty() {
            let mut valid = Vec::new();
            if self.active_group_filter.contains(&GroupFilterId::Ungrouped) {
                valid.push(GroupFilterId::Ungrouped);
            }
            for g in groups {
                let id = GroupFilterId::Group(g.id.clone());
                if !g.hidden && self.active_group_filter.contains(&id) {
                    valid.push(id);
                }
            }
            if !valid.is_empty() {
                return valid;
            }
        }
        let any_hidden = groups.iter().any(|g| g.hidden);
        let ungrouped_hidden = !self.switch_hidden_ungrouped.is_empty();
        if any_hidden && !ungrouped_hidden {
            let mut visible = vec![GroupFilterId::Ungrouped];
            for g in groups.iter().filter(|g| !g.hidden) {
                visible.push(GroupFilterId::Group(g.id.clone()));
            }
            return visible;
        }
        if ungrouped_hidden {
            let visible: Vec<_> = groups
                .iter()
                .filter(|g| !g.hidden)
                .map(|g| GroupFilterId::Group(g.id.clone()))
                .collect();
            if !visible.is_empty() && (any_hidden || visible.len() == 1) {
                return visible;
            }
        }
        Vec::new()
    }

    pub(super) fn current_switch_target(&self) -> SwitchTarget {
        let groups = self.workspace.groups();
        let active = self.current_visible_group_ids();
        if active.len() == 1 {
            match &active[0] {
                GroupFilterId::Ungrouped => return SwitchTarget::Ungrouped,
                GroupFilterId::Group(id) => {
                    if let Some(idx) = groups.iter().position(|g| &g.id == id) {
                        return SwitchTarget::Group(idx);
                    }
                }
            }
        }
        let hidden_flags: Vec<bool> = groups.iter().map(|g| g.hidden).collect();
        detect_current(&hidden_flags, !self.switch_hidden_ungrouped.is_empty())
    }

    pub(super) unsafe fn apply_visible_groups(&mut self, active_ids: &[GroupFilterId]) {
        let groups = self.workspace.groups();
        let mut valid = Vec::new();
        if active_ids.contains(&GroupFilterId::Ungrouped) {
            valid.push(GroupFilterId::Ungrouped);
        }
        for g in groups {
            let id = GroupFilterId::Group(g.id.clone());
            if active_ids.contains(&id) {
                valid.push(id);
            }
        }
        let all_selected = valid.contains(&GroupFilterId::Ungrouped)
            && groups
                .iter()
                .all(|g| valid.contains(&GroupFilterId::Group(g.id.clone())));
        if valid.is_empty() || all_selected {
            let _ = self.show_all_groups(false);
            return;
        }
        if let Err(error) = self.switch_filter(valid) {
            eprintln!("native-group-multi-apply: {error}");
        }
    }

    pub(super) unsafe fn restore_switch_hidden_ungrouped(&mut self) {
        let hidden = std::mem::take(&mut self.switch_hidden_ungrouped);
        for id in hidden {
            if self.workspace.group_of(&id).is_some() {
                continue;
            }
            if let Some(doc) = self
                .documents
                .iter()
                .find(|d| d.state.unit_id == id && d.is_alive())
            {
                if !doc.state.group_hidden.get() && tray::is_hidden(&doc.state) {
                    tray::restore_window_noactivate(doc.window.0, &doc.state);
                }
            } else if let Some(session) = self
                .live_sessions
                .iter()
                .find(|s| s.unit_id() == &id && s.is_alive())
            {
                session.set_switch_hidden(false);
            }
        }
    }

    pub(super) unsafe fn switch_filter(&mut self, active: Vec<GroupFilterId>) -> Result<()> {
        let all = active.is_empty();
        let hide_ungrouped = !all && !active.contains(&GroupFilterId::Ungrouped);
        let selected: std::collections::HashSet<_> = active
            .iter()
            .filter_map(|item| match item {
                GroupFilterId::Group(id) => Some(id),
                GroupFilterId::Ungrouped => None,
            })
            .collect();
        let visible = |id: &crate::workspace_id::UnitId| all || selected.contains(id);
        // Stage all fallible tray installations before showing any previously hidden pin,
        // changing the filter, or publishing a Live visibility change.
        let mut staged: Vec<usize> = Vec::new();
        for (index, doc) in self.documents.iter().enumerate() {
            if !doc.is_alive() || tray::is_hidden(&doc.state) {
                continue;
            }
            let group = self.workspace.group_of(&doc.state.unit_id);
            let should_hide = match group {
                Some(g) => !g.hidden && !visible(&g.id),
                None => hide_ungrouped && doc.state.canvas.borrow().pinned,
            };
            if !should_hide {
                continue;
            }
            if let Err(error) = tray::groups::hide_for_group_switch(doc.window.0, &doc.state) {
                for index in staged {
                    let prev = &self.documents[index];
                    tray::restore_window_noactivate(prev.window.0, &prev.state);
                }
                return Err(error);
            }
            staged.push(index);
        }
        for index in staged {
            let id = &self.documents[index].state.unit_id;
            if self.workspace.group_of(id).is_none() && !self.switch_hidden_ungrouped.contains(id) {
                self.switch_hidden_ungrouped.push(id.clone());
            }
        }
        self.workspace.set_group_visibility(visible);
        if hide_ungrouped {
            for session in &self.live_sessions {
                let id = session.unit_id();
                if session.belongs_to(&self.workspace)
                    && self.workspace.group_of(id).is_none()
                    && !self.switch_hidden_ungrouped.contains(id)
                    && session.set_switch_hidden(true)
                {
                    self.switch_hidden_ungrouped.push(id.clone());
                }
            }
        } else {
            self.restore_switch_hidden_ungrouped();
        }
        self.active_group_filter = active;
        self.sync_groups();
        Ok(())
    }

    pub(super) unsafe fn solo_ungrouped(&mut self, notify: bool) {
        self.apply_switch_target(SwitchTarget::Ungrouped, notify);
    }

    pub(super) unsafe fn solo_group_by_id(
        &mut self,
        id: &crate::workspace_id::UnitId,
        notify: bool,
    ) {
        if let Some(idx) = self.workspace.groups().iter().position(|g| g.id == *id) {
            self.apply_switch_target(SwitchTarget::Group(idx), notify);
        }
    }

    pub(super) unsafe fn apply_switch_target(&mut self, target: SwitchTarget, visible: bool) {
        let groups = self.workspace.groups();
        if groups.is_empty() {
            self.active_group_filter.clear();
            self.restore_switch_hidden_ungrouped();
            if visible {
                self.notify_group_switch(
                    otter_core::group_palette::DEFAULT_ACCENT_RGB,
                    crate::ui_text::text("group-hud-all").into(),
                    self.visible_pin_count(),
                    1,
                    0,
                );
            }
            return;
        }
        let active = match target {
            SwitchTarget::All => Vec::new(),
            SwitchTarget::Ungrouped => vec![GroupFilterId::Ungrouped],
            SwitchTarget::Group(idx) => {
                let Some(group) = groups.get(idx) else {
                    return;
                };
                vec![GroupFilterId::Group(group.id.clone())]
            }
        };
        if let Err(error) = self.switch_filter(active) {
            eprintln!("native-group-fast-switch: {error}");
            return;
        }

        if visible {
            let groups = self.workspace.groups();
            let ungrouped_cnt = self.ungrouped_pin_count();
            let has_ungrouped = ungrouped_cnt > 0 || target == SwitchTarget::Ungrouped;
            let (accent, label, count) = match target {
                SwitchTarget::All => (
                    otter_core::group_palette::DEFAULT_ACCENT_RGB,
                    crate::ui_text::text("group-hud-all").into(),
                    self.visible_pin_count(),
                ),
                SwitchTarget::Ungrouped => (
                    otter_core::group_palette::UNGROUPED_ACCENT_RGB,
                    crate::ui_text::text("workspace-group-ungrouped").into(),
                    ungrouped_cnt,
                ),
                SwitchTarget::Group(idx) => {
                    let g = &groups[idx];
                    let cnt = self.group_meta.borrow().count(idx);
                    (
                        otter_core::group_palette::color_for_index(idx),
                        g.name.clone(),
                        cnt,
                    )
                }
            };
            let (total_slots, active_slot) =
                hud_slots_with_ungrouped(groups.len(), has_ungrouped, target);
            self.notify_group_switch(accent, label, count, total_slots, active_slot);
        }
    }

    pub(super) unsafe fn settle_group_switch(&mut self, visible: bool) {
        let want_show_all = self.group_show_all.replace(false);
        let want_next = self.group_switch_next.replace(false);
        if !want_show_all && !want_next {
            return;
        }
        if self.modals.blocked()
            || self.capture_active.get()
            || self.exit_requested.get()
            || self.session_end.paused()
        {
            return;
        }
        if want_show_all {
            let _ = self.show_all_groups(visible);
            return;
        }
        let groups = self.workspace.groups();
        let next = if groups.is_empty() {
            SwitchTarget::All
        } else {
            next_target_with_ungrouped(
                groups.len(),
                self.ungrouped_pin_count() > 0,
                self.current_switch_target(),
            )
        };
        self.apply_switch_target(next, visible);
    }

    pub(super) unsafe fn notify_group_toast(&self, accent: u32, title: String, subtitle: String) {
        let owner = self
            .documents
            .first()
            .map(|d| d.window.0)
            .unwrap_or_default();
        let _ = silent_capture_toast::show_accented(
            owner,
            Some(silent_capture_toast::cursor()),
            ToastTone::Success,
            Some(accent),
            title,
            subtitle,
            ToastAction::None,
            Some(1500),
        );
    }

    unsafe fn notify_group_switch(
        &self,
        accent: u32,
        label: String,
        count: usize,
        total_slots: usize,
        active_slot: usize,
    ) {
        let count_text = crate::ui_text::format1("group-hud-count", "count", count as u32);
        let subtitle = if total_slots > 1 {
            format!("{count_text}  ·  {}/{}", active_slot + 1, total_slots)
        } else {
            count_text
        };
        self.notify_group_toast(accent, label, subtitle);
    }

    pub(super) fn visible_pin_count(&self) -> usize {
        let static_count = self
            .documents
            .iter()
            .filter(|d| {
                d.state.canvas.borrow().pinned
                    && !d.state.group_hidden.get()
                    && !tray::is_hidden(&d.state)
            })
            .count();
        let live_count = self
            .live_sessions
            .iter()
            .filter(|s| {
                !self
                    .workspace
                    .group_of(s.unit_id())
                    .is_some_and(|g| g.hidden)
                    && !self.switch_hidden_ungrouped.contains(s.unit_id())
            })
            .count();
        static_count + live_count
    }
}
