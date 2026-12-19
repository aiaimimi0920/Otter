//! On file-parameter completion, the UI owner validates configuration/topology before commit; one worker, with no queued background threads or idle timers.
use super::*;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "application_sticker_input_tests.rs"]
mod sticker_tests;
impl Application {
    pub(super) unsafe fn pending_parameter_files(&mut self, report: bool) -> Result<()> {
        if self.modals.blocked() {
            return Ok(());
        }
        if self.parameter_file_job.is_some()
            || self
                .documents
                .iter()
                .any(|d| d.state.parameter_file_request.borrow().is_some())
        {
            self.service_parameter_file_jobs(report)?;
        }
        // UI actions and background imports advance configuration through the same owner, then wake downstream nodes through the existing notification chain.
        for doc in &self.documents {
            if doc.state.sticker_input.take_changed() {
                self.propagate_created_child(&doc.state.unit_id);
            }
        }
        Ok(())
    }

    #[inline(never)]
    unsafe fn service_parameter_file_jobs(&mut self, report: bool) -> Result<()> {
        if let Some(job) = &self.parameter_file_job {
            if !job.topology.matches(&self.workspace)
                || !self.documents.iter().any(|doc| {
                    doc.state.unit_id == job.unit
                        && job.request.matches(&doc.state)
                        && doc.state.parameter_file_request.borrow().is_none()
                })
            {
                job.cancel();
            }
        }
        let completed = self.parameter_file_job.as_mut().and_then(|job| job.poll());
        if let Some(result) = completed {
            let job = self.parameter_file_job.take().unwrap();
            if !job.cancelled() && job.topology.matches(&self.workspace) {
                if let Some(doc) = self
                    .documents
                    .iter()
                    .find(|doc| doc.state.unit_id == job.unit && job.request.matches(&doc.state))
                {
                    let commit = (|| -> Result<()> {
                        let value = result.map_err(|error| Error::new(E_FAIL, error))?;
                        let (id, value) = match (&job.request.target, value) {
                            (
                                super::super::parameter_file_input::Target::Sticker,
                                super::super::parameter_file_job::Loaded::Sticker(asset),
                            ) => {
                                return doc.state.sticker_input.set_asset(Some(asset));
                            }
                            (
                                super::super::parameter_file_input::Target::Parameter(id),
                                super::super::parameter_file_job::Loaded::Parameter(value),
                            ) => (id, value),
                            _ => {
                                return Err(Error::new(
                                    E_ABORT,
                                    crate::ui_text::text("app-file-import-target-expired"),
                                ))
                            }
                        };
                        let mut candidate = doc
                            .state
                            .selected_art
                            .borrow()
                            .as_ref()
                            .ok_or_else(|| {
                                Error::new(E_FAIL, crate::ui_text::text("app-capability-closed"))
                            })?
                            .parameters
                            .clone();
                        let changed = candidate
                            .set(id, Some(serde_json::Value::String(value)))
                            .map_err(|_| {
                                Error::new(
                                    E_INVALIDARG,
                                    crate::ui_text::text("app-file-parameter-limit"),
                                )
                            })?;
                        if changed {
                            super::super::execution_cancel::request(doc.window.0, &doc.state)?;
                            doc.state
                                .selected_art
                                .borrow_mut()
                                .as_mut()
                                .unwrap()
                                .parameters = candidate;
                            super::super::execution_start::parameter_changed(&doc.state);
                        }
                        Ok(())
                    })();
                    if let Err(error) = commit {
                        if !report {
                            return Err(error);
                        }
                        crate::desktop::modal_message::show(
                            Some(doc.window.0),
                            &HSTRING::from(error.to_string()),
                            w!("Otter"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                }
            }
        }
        if self.parameter_file_job.is_none() {
            for doc in &self.documents {
                let Some(request) = doc.state.parameter_file_request.borrow_mut().take() else {
                    continue;
                };
                if !request.matches(&doc.state) {
                    continue;
                }
                self.parameter_file_job = Some(
                    super::super::parameter_file_job::Job::start(
                        doc.state.unit_id.clone(),
                        request,
                        self.workspace.topology_stamp(),
                        self.execution_wake.callback(),
                    )
                    .map_err(|error| Error::new(E_FAIL, error.to_string()))?,
                );
                break;
            }
        }
        Ok(())
    }
}
