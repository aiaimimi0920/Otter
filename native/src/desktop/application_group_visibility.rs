//! Before hiding a group, establish tray restoration for every member; roll back this hide on failure rather than leaving windows permanently hidden.
use super::*;
use crate::{desktop::tray, workspace_id::UnitId};
impl Application {
    pub(super) unsafe fn set_group_hidden(&mut self, id: &UnitId, hidden: bool) -> Result<()> {
        self.set_group_hidden_with(
            id,
            hidden,
            |hwnd, state| tray::groups::hide_for_group_switch(hwnd, state),
            |hwnd, state| tray::restore_window_noactivate(hwnd, state),
        )
    }
    pub(super) unsafe fn set_group_hidden_with(
        &mut self,
        id: &UnitId,
        hidden: bool,
        mut hide: impl FnMut(HWND, &State) -> Result<()>,
        mut restore: impl FnMut(HWND, &State),
    ) -> Result<()> {
        let mut group = self
            .workspace
            .groups()
            .iter()
            .find(|group| group.id == *id)
            .cloned()
            .ok_or_else(|| {
                Error::new(E_INVALIDARG, crate::ui_text::text("app-group-unavailable"))
            })?;
        let members: Vec<_> = self
            .documents
            .iter()
            .filter(|document| {
                self.workspace
                    .group_of(&document.state.unit_id)
                    .is_some_and(|group| group.id == *id)
            })
            .map(|document| (document, tray::is_hidden(&document.state)))
            .collect();
        if hidden {
            for (index, (document, _)) in members.iter().enumerate() {
                if let Err(error) = hide(document.window.0, &document.state) {
                    for (previous, was_hidden) in &members[..index] {
                        if !was_hidden {
                            restore(previous.window.0, &previous.state);
                        }
                    }
                    return Err(error);
                }
            }
        }
        group.hidden = hidden;
        if let Err(error) = self.workspace.upsert_group(group) {
            if hidden {
                for (document, was_hidden) in &members {
                    if !was_hidden {
                        restore(document.window.0, &document.state);
                    }
                }
            }
            return Err(Error::new(
                E_FAIL,
                format!("Cannot update group visibility: {error:?}"),
            ));
        }
        for (document, was_hidden) in members {
            if hidden && !was_hidden {
                document.state.tray.hidden_by_group.set(true);
            } else if !hidden && document.state.tray.hidden_by_group.get() {
                restore(document.window.0, &document.state);
            }
        }
        Ok(())
    }

    /// Transfer visibility to the ungrouped filter only after all fallible hides succeed.
    pub(super) unsafe fn ungroup_targets(&mut self, targets: &[UnitId], hide: bool) -> Result<()> {
        let mut staged = Vec::new();
        let result = (|| {
            if hide {
                for doc in &self.documents {
                    if doc.is_alive()
                        && targets.contains(&doc.state.unit_id)
                        && !tray::is_hidden(&doc.state)
                    {
                        tray::groups::hide_for_group_switch(doc.window.0, &doc.state)?;
                        staged.push(doc);
                    }
                }
            }
            self.workspace.assign_group(targets, None).map_err(|error| {
                Error::new(E_INVALIDARG, format!("Invalid group selection: {error:?}"))
            })
        })();
        if let Err(error) = result {
            for doc in staged {
                tray::restore_window_noactivate(doc.window.0, &doc.state);
            }
            return Err(error);
        }
        if hide {
            for id in targets {
                if self.switch_hidden_ungrouped.contains(id) {
                    continue;
                }
                let owned =
                    self.documents.iter().any(|doc| {
                        doc.state.unit_id == *id && doc.state.tray.hidden_by_group.get()
                    }) || self.live_sessions.iter().any(|s| {
                        s.unit_id() == id
                            && s.belongs_to(&self.workspace)
                            && s.set_switch_hidden(true)
                    });
                if owned {
                    self.switch_hidden_ungrouped.push(id.clone());
                }
            }
        }
        Ok(())
    }

    pub(super) unsafe fn leave_groups(&mut self, targets: &[UnitId]) -> Result<()> {
        use crate::desktop::tray_groups_flyout::GroupFilterId;
        let hide = !self.active_group_filter.is_empty()
            && !self.active_group_filter.contains(&GroupFilterId::Ungrouped);
        self.ungroup_targets(targets, hide)
    }
}
