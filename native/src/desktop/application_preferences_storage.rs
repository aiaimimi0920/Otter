//! Dispatch after the window callback. The application owns work until publication, independently
//! of the lifetime of the modeless Preferences window and its Apply/Cancel transaction.
use super::*;
use preferences_dialog::preferences_storage::{CacheCleanup, Clear, Feedback, Request};
use std::path::PathBuf;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "application_preferences_storage_tests.rs"]
mod tests;

pub(in crate::desktop::application) enum Cleanup {
    Cache(PathBuf, CacheCleanup),
    Library,
    History(u64),
}

impl Application {
    pub(in crate::desktop::application) fn clearing_preferences_library(&self) -> bool {
        matches!(self.storage_cleanup, Some(Cleanup::Library))
    }

    unsafe fn start_preferences_cleanup(
        &mut self,
        request: Request,
    ) -> std::result::Result<Cleanup, Feedback> {
        if self.storage_cleanup.is_some()
            || self.modals.blocked()
            || self.preferences_busy()
            || self.naming_save_job.is_some()
            || self.preferences_profile_dir() != request.root
            || !self.documents.iter().any(|doc| doc.is_alive())
        {
            return Err(Feedback::Changed);
        }
        match request.action {
            Clear::Cache => {
                let root = request.root.ok_or(Feedback::Changed)?;
                let job = CacheCleanup::start(root.clone(), self.execution_wake.callback())
                    .map_err(|_| Feedback::Failed)?;
                Ok(Cleanup::Cache(root, job))
            }
            Clear::Library(kind) => {
                let source = request.source.ok_or(Feedback::Changed)?;
                let receipt = self
                    .capture_session_receipt()
                    .map_err(|_| Feedback::Changed)?;
                if !receipt.original().same_storage(&source) {
                    return Err(Feedback::Changed);
                }
                let job = save_snapshot::job::Job::start_library_clear(
                    source,
                    kind,
                    self.execution_wake.callback(),
                )
                .map_err(|_| Feedback::Failed)?;
                self.save_job = Some((receipt, job));
                self.sync_frozen_menu();
                Ok(Cleanup::Library)
            }
            Clear::History => {
                let revision = {
                    let mut view = self.capture_history.view.borrow_mut();
                    // Queued and encoding captures have not advanced the displayed revision.
                    // Clearing now would discard those unseen captures as well.
                    if request.revision != Some(view.revision)
                        || view.data.screenshots.is_empty()
                        || !view.captures.is_empty()
                        || view.encoding.is_some()
                    {
                        return Err(Feedback::Changed);
                    }
                    view.clear_screenshots();
                    view.revision
                };
                // Let the history owner handle late loads, previous saves, lock and recovery.
                self.capture_history.poll();
                Ok(Cleanup::History(revision))
            }
        }
    }

    unsafe fn poll_preferences_cleanup(&mut self, visible: bool) -> Result<Option<Feedback>> {
        let feedback = match &self.storage_cleanup {
            None => return Ok(None),
            Some(Cleanup::Cache(root, job)) => {
                let Some(result) = job.poll() else {
                    return Ok(None);
                };
                if self.preferences_profile_dir().as_ref() != Some(root) {
                    Feedback::Changed
                } else {
                    Feedback::Cache(result)
                }
            }
            Some(Cleanup::History(revision)) => match self.capture_history.persisted(*revision) {
                None => return Ok(None),
                Some(true) => Feedback::Done,
                Some(false) => Feedback::HistoryUnsaved,
            },
            Some(Cleanup::Library) => {
                if self.modals.blocked() {
                    return Ok(None);
                }
                // Only poll_reference may publish bytes: it rechecks cancellation and the entire
                // workspace receipt. The ordinary menu poll yields this slot while we own it.
                let result = if self
                    .save_job
                    .as_ref()
                    .is_some_and(|(_, job)| job.is_library_update())
                {
                    let result = self.poll_reference();
                    if self.save_job.is_some() {
                        return Ok(None);
                    }
                    result
                } else {
                    Err(Error::new(E_ABORT, "Storage cleanup was interrupted"))
                };
                self.sync_frozen_menu();
                if self.preferences_window.is_none() {
                    self.storage_cleanup = None;
                    self.reference_result(result, visible)?;
                    return Ok(None);
                }
                if result.is_ok() {
                    Feedback::Done
                } else {
                    Feedback::Failed
                }
            }
        };
        self.storage_cleanup = None;
        Ok(Some(feedback))
    }

    pub(super) unsafe fn process_preferences_storage(&mut self, visible: bool) -> Result<()> {
        if self.preferences_window.is_none() && self.storage_cleanup.is_none() {
            return Ok(());
        }
        // Consume a click before Session::poll can retire an immediately cancelled dialog.
        let request = self
            .preferences_window
            .as_mut()
            .and_then(|s| s.take_storage_request());
        let feedback = if let Some(request) = request {
            match self.start_preferences_cleanup(request) {
                Ok(job) => {
                    self.storage_cleanup = Some(job);
                    // Even a job without a store (session-only history) needs one settle tick.
                    (self.execution_wake.callback())();
                    None
                }
                Err(reason) => Some(reason),
            }
        } else {
            self.poll_preferences_cleanup(visible)?
        };
        if let Some(session) = &mut self.preferences_window {
            let view = self.capture_history.view.borrow();
            session.sync_storage(
                self.restored_session
                    .as_ref()
                    .map(|record| &record.original),
                view.revision,
                view.data.screenshots.len(),
                self.storage_cleanup.is_some(),
                feedback,
            );
        }
        Ok(())
    }
}
