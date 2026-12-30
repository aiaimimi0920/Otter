//! User-enabled event-driven settings saving; one slot, no idle timer, and disable on error instead of continuous retries.
use super::*;
use std::path::PathBuf;

impl Application {
    pub(super) unsafe fn pending_naming_save_auto_with(
        &mut self,
        choose: impl FnOnce(HWND, &State) -> Result<Option<PathBuf>>,
    ) -> Result<Option<String>> {
        let enabled = self.naming_autosave.get();
        let waiting_exit = self.exit_requested.get() && self.naming_autosave_blocks_exit();
        let result = self
            .schedule_naming_autosave()
            .and_then(|()| self.pending_naming_save_with(choose));
        if enabled && result.is_err() {
            self.naming_autosave.set(false);
            self.naming_autosave_request = false;
            self.exit_requested.set(false);
        } else if waiting_exit && !self.naming_autosave_blocks_exit() {
            // Application exit was waiting for settings save; reenter exit confirmation after completion instead of destroying windows on the save stack.
            PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0))?;
        }
        result.map_err(|error| {
            if enabled {
                Error::new(
                    error.code(),
                    crate::ui_text::format1(
                        "action-naming-autosave-failed",
                        "error",
                        error.to_string(),
                    ),
                )
            } else {
                error
            }
        })
    }
    unsafe fn schedule_naming_autosave(&mut self) -> Result<()> {
        if !self.naming_autosave.get()
            || self.modals.blocked()
            || self.naming_save_job.is_some()
            || self.naming_import_job.is_some()
            || self.locale_busy()
        {
            return Ok(());
        }
        // Explicit user save-as/save takes priority and must not be relabeled as automatic work.
        if self.wave3_prefs_update_requested.replace(false) {
            let mut rt = self.runtime_prefs.borrow_mut();
            rt.auto_zoom = self.auto_zoom_prefs.get();
            rt.step_capture = crate::desktop::sop_capture_session::prefs();
            rt.long_capture = self.long_capture_prefs.get();
            rt.delay_capture = self.delay_capture_prefs.get();
            drop(rt);
            self.ruler_update_requested.set(true);
        }
        if self.ruler_update_requested.get()
            || self.documents.iter().any(|doc| {
                doc.state.naming_save_requested.get() || doc.state.naming_update_requested.get()
            })
        {
            return Ok(());
        }
        let source = self.naming_source.as_ref();
        if source.is_none() && self.naming_profile_target.is_none() {
            return Err(Error::new(
                E_INVALIDARG,
                crate::ui_text::text("action-naming-load-first"),
            ));
        }
        if source.is_some_and(|source| source.recovery_target().is_some()) {
            return Err(Error::new(
                E_INVALIDARG,
                crate::ui_text::text("action-naming-recovery-save"),
            ));
        }
        if source
            .is_some_and(|source| !std::sync::Arc::ptr_eq(source.document(), &self.naming_document))
        {
            return Err(Error::new(
                E_ABORT,
                "Settings source no longer matches document",
            ));
        }
        if !self.preferences_changed() {
            return Ok(());
        }
        if let Some(doc) = self.documents.iter().find(|doc| doc.is_alive()) {
            doc.state.naming_update_requested.set(true);
            self.naming_autosave_request = true;
        }
        Ok(())
    }
    pub(super) fn naming_autosave_blocks_exit(&self) -> bool {
        self.naming_save_job.is_some()
            || self.ruler_update_requested.get()
            || self.wave3_prefs_update_requested.get()
            || self.documents.iter().any(|doc| {
                (unsafe { doc.is_alive() })
                    && (doc.state.naming_update_requested.get()
                        || doc.state.naming_save_requested.get())
            })
            || self.naming_autosave.get()
                && (self.naming_save_job.is_some()
                    || self.preferences_changed()
                    || (self.naming_source.is_none() && self.naming_profile_target.is_none()))
    }
    fn preferences_changed(&self) -> bool {
        *self.naming.borrow() != *self.naming_document.naming()
            || self.naming_document.cache_policy().ok() != Some(self.cache_policy.get())
            || self.naming_document.recycle_policy().ok() != Some(self.recycle_policy)
            || self.naming_document.ruler_options().ok() != Some(self.ruler_options.get())
            || self.naming_document.pin_opacity_floor_locked().ok()
                != Some(self.opacity_floor_locked.get())
            || self
                .naming_document
                .shortcut_settings()
                .ok()
                .map(|s| s.policy)
                != Some(self.shortcut_policy.borrow().clone())
            || self
                .naming_document
                .pin_interaction()
                .ok()
                .map(|s| s.policy)
                != Some(self.pin_interaction.get())
            || self.naming_document.local_runtime_prefs().ok()
                != Some(self.runtime_prefs.borrow().clone())
    }
}
