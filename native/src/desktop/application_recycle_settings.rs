//! Application-wide recycle preferences; modal drafts leave the source baseline unchanged, confirmation triggers pruning, and persistence still uses settings save.
use super::*;
use crate::desktop::preferences_dialog::{self, Draft, Page};
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
use crate::session_library::recycle::policy::Policy;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_recycle_settings_smoke.rs"]
pub(in crate::desktop::application) mod smoke;
impl Application {
    pub(in crate::desktop::application) unsafe fn process_recycle_settings(
        &mut self,
        visible: bool,
    ) -> Result<()> {
        let result = self
            .edit_preferences_with(|_, hwnd, page, old| preferences_dialog::show(hwnd, page, old));
        self.reference_result(result, visible)
    }
    #[cfg(any(test, debug_assertions, feature = "smoke-test"))]
    unsafe fn edit_recycle_settings_with(
        &mut self,
        choose: impl FnOnce(&Self, HWND, Policy) -> Option<Policy>,
    ) -> Result<()> {
        self.edit_preferences_with(|app, hwnd, _, mut old| {
            old.recycle = choose(app, hwnd, old.recycle)?;
            Some(old)
        })
    }
    unsafe fn edit_preferences_with(
        &mut self,
        choose: impl FnOnce(&Self, HWND, Page, Draft) -> Option<Draft>,
    ) -> Result<()> {
        if self.modals.blocked() {
            return Ok(());
        }
        let (request, page) = {
            let mut view = self.frozen_library.borrow_mut();
            (
                view.configure_recycle.take(),
                std::mem::take(&mut view.preferences_page),
            )
        };
        let Some(unit) = request else {
            return Ok(());
        };
        if self.save_job.is_some() || self.restore_job.is_some() || self.exit_requested.get() {
            return Err(Error::new(
                E_ABORT,
                "Workspace is busy during recycle settings request",
            ));
        }
        let doc = self
            .documents
            .iter()
            .find(|doc| doc.state.unit_id == unit && doc.is_alive())
            .ok_or_else(|| Error::new(E_ABORT, "Recycle settings requester closed"))?;
        let hwnd = doc.window.0;
        let flag = doc.state.file_dialog.clone();
        let before = Draft {
            naming: self.naming.borrow().clone(),
            cache: self.cache_policy.get(),
            recycle: self.recycle_policy,
        };
        let source = self.naming_document.clone();
        let guard = crate::desktop::file_dialog::Guard::begin(&flag)
            .ok_or_else(|| Error::new(E_ABORT, "Another dialog is active"))?;
        let next = choose(self, hwnd, page, before.clone());
        drop(guard);
        let Some(next) = next else {
            return Ok(());
        };
        next.naming
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, format!("{error:?}")))?;
        next.cache
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, error))?;
        next.recycle
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, error))?;
        if self.source_window(&unit) != Some(hwnd)
            || self.recycle_policy != before.recycle
            || self.cache_policy.get() != before.cache
            || *self.naming.borrow() != before.naming
            || !std::sync::Arc::ptr_eq(&source, &self.naming_document)
        {
            return Err(Error::new(
                E_ABORT,
                "Recycle preferences changed during dialog",
            ));
        }
        *self.naming.borrow_mut() = next.naming;
        self.cache_policy.set(next.cache);
        if next.recycle != before.recycle {
            self.recycle_policy = next.recycle;
            self.schedule_recycle_maintenance();
        }
        Ok(())
    }
}
