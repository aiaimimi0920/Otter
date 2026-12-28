//! Cross-Pin synchronization and coalesced background persistence for last-used tool styles.
use super::{Owner, Shared};
use crate::{app_settings_document::Document, desktop::canvas::Canvas};
use otter_runtime::tool_profiles::SavedToolProfiles;

impl Owner {
    pub(super) fn project_tool_profiles(&mut self, document: &Document) {
        if let Some(saved) = document
            .last_tool_profiles()
            .expect("validated last tool profiles")
        {
            if self.dirty_tool_profiles.is_none()
                && self.last_tool_profiles.as_ref() != Some(&saved)
            {
                self.last_tool_profiles = Some(saved);
                self.tool_profile_revision = self.tool_profile_revision.wrapping_add(1).max(1);
            }
        }
    }
}

impl Shared {
    pub(in crate::desktop) fn install_startup_tool_profiles(&self, document: &Document) {
        let mut owner = self.0.borrow_mut();
        owner.theme = Some(document.ui_theme().expect("validated theme"));
        owner.project_tool_profiles(document);
        drop(owner);
        crate::desktop::strip_theme::publish(self.ui_theme());
    }

    /// Synchronizes any newer shared tool-profile snapshot into `c` in O(1) when unchanged.
    pub(in crate::desktop) fn sync_to_canvas(&self, c: &mut Canvas) {
        let (rev, saved) = {
            let owner = self.0.borrow();
            (
                owner.tool_profile_revision,
                owner.last_tool_profiles.clone(),
            )
        };
        if rev == 0 || c.tool_profile_revision == rev {
            return;
        }
        let Some(saved) = saved else {
            c.tool_profile_revision = rev;
            return;
        };
        if saved.apply_to(&mut c.tool_profiles).is_ok() {
            c.erase_annotations_only = saved.erase_annotations_only;
            c.editor
                .sync_default_spotlight_percent(saved.spotlight_percent);
            if c.selected_indices_ref().is_empty() {
                let refreshed = c.tool_profiles.active_style_for(c.tool, c.editor.style());
                c.editor.set_style(refreshed);
            }
        }
        c.tool_profile_revision = rev;
    }

    /// Captures `c`'s active creation tool defaults into the shared owner and schedules a
    /// background write to `settings.json` whenever a writable profile context is available.
    pub(in crate::desktop) fn remember_from_canvas(&self, c: &mut Canvas) {
        if c.selected_indices_ref().is_empty() && c.inline_text_hidden.is_none() {
            c.tool_profiles.record_active(c.tool, c.editor.style());
        }
        let captured = SavedToolProfiles::capture(
            &c.tool_profiles,
            c.erase_annotations_only,
            c.editor.spotlight_percent(),
        );
        if captured.validate().is_err() {
            return;
        }
        {
            let mut owner = self.0.borrow_mut();
            if owner.last_tool_profiles.as_ref() == Some(&captured) {
                c.tool_profile_revision = owner.tool_profile_revision;
                return;
            }
            let next_rev = owner.tool_profile_revision.wrapping_add(1).max(1);
            owner.tool_profile_revision = next_rev;
            owner.last_tool_profiles = Some(captured.clone());
            owner.dirty_tool_profiles = Some(captured);
            c.tool_profile_revision = next_rev;
        }
        self.flush_dirty_tool_profiles();
    }

    pub(super) fn flush_dirty_tool_profiles(&self) {
        let pending = {
            let mut owner = self.0.borrow_mut();
            if owner.context.is_none() || owner.job.is_some() {
                return;
            }
            owner.dirty_tool_profiles.take()
        };
        let Some(saved) = pending else {
            return;
        };
        if let Err(err) = self.start_silent(move |doc| doc.set_last_tool_profiles(&saved)) {
            eprintln!("native-tool-profiles-save: {err}");
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "tool_style_memory_tests.rs"]
mod style_memory_tests;
