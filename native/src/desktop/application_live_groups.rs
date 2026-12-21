//! Publish Live group selections in the application loop; accept only the current workspace and complete group snapshot captured when the menu opened.
use super::*;
#[path = "application_live_group_name.rs"]
mod name;
use crate::desktop::composition::live::window::groups::Action;
impl Application {
    pub(in crate::desktop::application) fn sync_live_groups(&self) {
        if self.live_sessions.is_empty() {
            return;
        }
        self.publish_live_groups(&self.build_group_meta());
    }
    pub(in crate::desktop::application) fn publish_live_groups(
        &self,
        meta: &crate::desktop::group_menu::Meta,
    ) {
        if self.live_sessions.is_empty() {
            return;
        }
        let new_group_chord = self.shortcut_policy.borrow().chord("pin.group-new");
        for session in &self.live_sessions {
            session.sync_group_menu_extras(meta.ungrouped_count, new_group_chord);
            let filtered_out = self.switch_hidden_ungrouped.contains(session.unit_id());
            if let Err(error) = session.sync_groups(&self.workspace, meta, filtered_out) {
                eprintln!("Live group menu update failed: {error}");
            }
        }
    }
    pub(in crate::desktop::application) unsafe fn process_live_groups(
        &mut self,
        report: bool,
    ) -> Result<bool> {
        let mut changed = false;
        let requests: Vec<_> = self
            .live_sessions
            .iter()
            .filter_map(|session| {
                session
                    .take_group_request()
                    .map(|request| (session.unit_id().clone(), request))
            })
            .collect();
        for (unit, request) in requests {
            if !self.live_sessions.iter().any(|session| {
                session.unit_id() == &unit
                    && session.is_alive()
                    && session.belongs_to(&self.workspace)
            }) || !request.matches(&self.workspace, &unit)
            {
                continue;
            }
            let result = match &request.action {
                Action::Assign(Some(target)) => {
                    let targets = self.group_targets(&unit);
                    self.toggle_group_membership(&targets, target)
                        .map(|()| true)
                }
                Action::Assign(None) => {
                    let targets = self.group_targets(&unit);
                    self.leave_groups(&targets).map(|()| true)
                }
                Action::Create => {
                    let targets = self.group_targets(&unit);
                    let name = otter_core::group_palette::next_default_name(
                        crate::ui_text::text("workspace-group-default-prefix"),
                        self.workspace.groups().iter().map(|g| g.name.as_str()),
                    );
                    self.create_group_for(&targets, name, report).map(|()| true)
                }
                Action::Rename(_) => self.edit_live_group_with(&unit, &request, |_, hwnd, name| {
                    crate::desktop::shape_dialog::show_group_name(hwnd, name)
                }),
                Action::Solo(id) => {
                    self.solo_group_by_id(id, report);
                    Ok(true)
                }
                Action::SoloUngrouped => {
                    self.solo_ungrouped(report);
                    Ok(true)
                }
                Action::Hide(id) => self.set_group_hidden(id, true).map(|()| true),
                Action::Unlock(id) => self.set_group_locked(id, false).map(|()| true),
                Action::Delete(id) => self.delete_group(id).map(|()| true),
                Action::DeleteAllEmpty => self.delete_all_empty_groups().map(|()| true),
                Action::ShowAll => self.show_all_groups(report).map(|()| true),
            };
            if let Err(error) = result {
                let message = crate::ui_text::format1(
                    "app-live-group-change-failed",
                    "error",
                    error.to_string(),
                );
                if !report {
                    return Err(Error::new(E_FAIL, message));
                }
                crate::desktop::modal_message::show(
                    None,
                    &HSTRING::from(message),
                    w!("Otter"),
                    MB_OK | MB_ICONWARNING,
                );
            } else {
                changed |= result.unwrap();
            }
        }
        Ok(changed)
    }
}
