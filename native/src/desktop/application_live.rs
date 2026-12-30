//! Application-owned Live sessions: create outside callbacks, settle after each message, and wait on real thread handles alongside UI messages.
use super::*;
use crate::{desktop::composition::live::session::Session, live_job::MAX_SESSIONS};
use std::os::windows::io::AsRawHandle;
#[path = "application_live_freeze.rs"]
pub(super) mod freeze;
#[path = "application_live_groups.rs"]
mod groups;
#[path = "application_live_pin.rs"]
mod pin;
#[path = "application_live_recycle.rs"]
mod recycle;
#[path = "application_live_shutdown.rs"]
mod shutdown;
#[path = "application_live_source.rs"]
mod source;
#[path = "application_surface_journal.rs"]
mod surface_journal;
#[path = "application_surface_shutdown.rs"]
mod surface_shutdown;
#[path = "application_live_wait.rs"]
pub(super) mod wait;
#[path = "application_live_workspace.rs"]
mod workspace;
// Each remote session has Ready+completion or frame+completion, at most two handles; reserve one slot for message waiting.
const MAX_WAIT_HANDLES: usize =
    MAX_SESSIONS * 3 + 7 + crate::desktop::composition::relay::sessions::MAX_SESSIONS * 2;
const _: () = assert!(MAX_WAIT_HANDLES <= 63);
pub(super) fn fits_wait_budget(live: usize, surfaces: usize) -> bool {
    live.checked_mul(3)
        .and_then(|n| {
            n.checked_add(7 + crate::desktop::composition::relay::sessions::MAX_SESSIONS * 2)
        })
        .and_then(|n| n.checked_add(surfaces))
        .is_some_and(|n| n <= MAX_WAIT_HANDLES)
}

fn append_wait_handle(handles: &mut [HANDLE], count: &mut usize, handle: HANDLE) -> Result<()> {
    if handles[..*count].contains(&handle) {
        return Ok(());
    }
    let slot = handles
        .get_mut(*count)
        .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Live wait set exhausted"))?;
    *slot = handle;
    *count += 1;
    Ok(())
}

impl Application {
    pub(super) fn shutdown_live(&mut self) -> Result<()> {
        let result = shutdown::drain(
            &mut self.live_sessions,
            &mut self.live_visibility,
            &mut self.authorization_owner,
            &mut self.remote_sessions,
        );
        self.retain_workspace_owners();
        result
    }
    unsafe fn poll_live(&mut self, visible: bool) -> Result<()> {
        self.poll_remote_live(visible)?;
        self.live_visibility
            .poll()
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        let mut index = 0;
        while index < self.live_sessions.len() {
            self.live_sessions[index].resume_minimized_source(&mut self.live_visibility);
            match self.live_sessions[index].poll() {
                None => {
                    let notice = self.live_sessions[index].take_input_notice().map(|owner| {
                        (
                            owner,
                            self.live_sessions[index]
                                .take_input_error()
                                .unwrap_or_default(),
                        )
                    });
                    index += 1;
                    // Do not hold Session borrows across modal message pumps; failure stops only source control while capture continues.
                    if let Some((owner, error)) = notice {
                        if visible && IsWindowVisible(owner).as_bool() {
                            crate::desktop::modal_message::show(
                                Some(owner),
                                &HSTRING::from(crate::ui_text::format1(
                                    "action-live-control-failed",
                                    "error",
                                    error.to_string(),
                                )),
                                w!("Otter"),
                                MB_OK | MB_ICONWARNING,
                            );
                        }
                    }
                }
                Some(result) => {
                    self.live_sessions.swap_remove(index);
                    self.retain_workspace_owners();
                    if let Err(error) = result {
                        if !visible {
                            return Err(Error::new(E_FAIL, error));
                        }
                        crate::desktop::modal_message::show(
                            None,
                            &HSTRING::from(crate::ui_text::format1(
                                "action-live-stopped",
                                "error",
                                error.to_string(),
                            )),
                            w!("Otter"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                }
            }
        }
        let mut layers = Vec::new();
        for session in &self.live_sessions {
            session.popup_layer_leases(&mut layers);
        }
        self.live_visibility
            .sync_popup_layers(&layers)
            .and_then(|_| self.live_visibility.poll())
            .map_err(|error| Error::new(E_FAIL, error.to_string()))
    }
    pub(super) unsafe fn process_live(&mut self, visible: bool) -> Result<()> {
        self.settle_live_pins(visible)?;
        self.poll_live(visible)?;
        let recycle = self.process_live_recycle();
        self.reference_result(recycle, visible)?;
        if let Err(error) = self.process_live_freeze(visible) {
            if !visible {
                return Err(error);
            }
            crate::desktop::modal_message::show(
                None,
                &HSTRING::from(crate::ui_text::format1(
                    "action-live-retain-failed",
                    "error",
                    error.to_string(),
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
        for index in 0..self.documents.len() {
            let document = &self.documents[index];
            let request = document.state.live_request.borrow_mut().take();
            let Some(request) = request else {
                continue;
            };
            if !document.is_alive() || self.exit_requested.get() {
                continue;
            }
            let source = document.state.unit_id.clone();
            let result = (|| -> Result<()> {
                if self.live_sessions.len() >= MAX_SESSIONS
                    || self.workspace.units().len() >= crate::workspace::MAX_UNITS
                    || !fits_wait_budget(
                        self.live_sessions.len() + 1,
                        self.surface_windows.wait_budget(),
                    )
                {
                    return Err(Error::new(E_OUTOFMEMORY, "Live session limit reached"));
                }
                // Reserve owner capacity first; display failure drops the local session, stops capture, and reaps the thread.
                self.live_sessions
                    .try_reserve(1)
                    .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot allocate Live owner"))?;
                use crate::desktop::capture_input::live::Request;
                let session = match request {
                    Request::Region(screen) => Session::start_region(screen),
                    Request::Window(target, meta) => {
                        self.start_live_window(target, None).map(|mut s| {
                            s.naming = meta;
                            s
                        })
                    }
                    Request::WindowRegion(target, crop, meta) => {
                        self.start_live_window(target, Some(crop)).map(|mut s| {
                            s.naming = meta;
                            s
                        })
                    }
                }
                .map_err(crate::live_job::startup_error)?;
                self.admit_live(session, visible)?;
                Ok(())
            })();
            if let Err(error) = result {
                if !visible {
                    return Err(error);
                }
                crate::desktop::modal_message::show(
                    self.source_window(&source),
                    &HSTRING::from(crate::ui_text::format1(
                        "action-live-start-failed",
                        "error",
                        error.message(),
                    )),
                    w!("Otter"),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
        Ok(())
    }
    pub(super) unsafe fn start_live_window(
        &mut self,
        target: crate::live_window_target::Target,
        crop: Option<crate::live_window_target::region::Crop>,
    ) -> std::io::Result<Session> {
        // Record the user-selected source's physical visible outer frame before hide/restore protection takes over.
        let frame = target.frame_bounds().map_err(|error| {
            if target.validate().is_err() {
                std::io::Error::other(crate::ui_text::text("action-live-source-closed"))
            } else {
                std::io::Error::other(error)
            }
        })?;
        let screen = crop
            .map(|crop| crop.screen(frame))
            .transpose()
            .map_err(|_| std::io::Error::other(crate::ui_text::text("action-live-size-changed")))?
            .unwrap_or(frame);
        let protection = self.live_visibility.acquire(target.clone())?;
        Session::start_window_region(target, crop, screen).map(|mut session| {
            session.protect(protection);
            session
        })
    }
    pub(super) unsafe fn next_live_message(&mut self, message: &mut MSG) -> Result<i32> {
        if self.session_end.paused() {
            return wait::next(&[], message);
        }
        self.process_authorization();
        self.surface_windows
            .poll(crate::desktop::surface_windows::now_ms()?)?;
        self.poll_live(true)?;
        let mut handles = [HANDLE::default(); MAX_WAIT_HANDLES];
        let mut count = 0;
        for session in &self.live_sessions {
            for handle in [
                session.completion_handle(),
                session.source_process_handle(),
                session.input_completion_handle(),
            ]
            .into_iter()
            .flatten()
            {
                let handle = HANDLE(handle.as_raw_handle());
                append_wait_handle(&mut handles, &mut count, handle)?;
            }
        }
        for handle in [
            self.live_visibility.completion_handle(),
            self.live_visibility.child_handle(),
            self.live_visibility.input_handle(),
        ]
        .into_iter()
        .flatten()
        {
            append_wait_handle(&mut handles, &mut count, HANDLE(handle.as_raw_handle()))?;
        }
        for handle in self.authorization_owner.wait_handles() {
            append_wait_handle(&mut handles, &mut count, HANDLE(handle.as_raw_handle()))?;
        }
        for handle in self.remote_sessions.wait_handles() {
            append_wait_handle(&mut handles, &mut count, HANDLE(handle.as_raw_handle()))?;
        }
        if let Some(handle) = self.projection_receive.wait_handle() {
            // The original accept Slot remains in Hold; borrow only the continuation Job's original thread handle here, without creating a new event.
            append_wait_handle(&mut handles, &mut count, HANDLE(handle.as_raw_handle()))?;
        }
        if let Some(handle) = self.projection_edit.wait_handle() {
            // edit and receiver admission are mutually exclusive and share the original receive wait slot without expanding Windows' 63-handle budget.
            append_wait_handle(&mut handles, &mut count, HANDLE(handle.as_raw_handle()))?;
        }
        for handle in self.surface_windows.wait_handles() {
            append_wait_handle(&mut handles, &mut count, HANDLE(handle.as_raw_handle()))?;
        }
        let now_ms = crate::desktop::surface_windows::now_ms()?;
        let deadline = self
            .surface_windows
            .deadline(now_ms)?
            .into_iter()
            .chain(self.remote_sessions.resource_deadline(now_ms))
            .chain(self.projection_receive.deadline(now_ms))
            .chain(self.projection_cleanup.deadline())
            .chain(self.projection_edit.deadline(now_ms))
            .chain(self.projection_sender.deadline(now_ms))
            .chain(self.projection_policy_deadline())
            .chain(self.account_projection.deadline())
            .chain(self.catalog.borrow().job.deadline())
            .chain(self.extensions.deadline())
            .chain(self.extension_commands.deadline())
            .chain(self.execution_jobs.deadline())
            .chain(self.display_composition.borrow().deadline())
            .chain(self.restore_reap_deadline())
            .chain(self.save_reap_deadline())
            .chain(self.naming_save_reap_deadline())
            .chain(self.locale_reap_deadline())
            .chain(self.locale_remote.deadline())
            .chain(self.shortcut_remote.deadline())
            .chain(self.pin_interaction_remote.deadline())
            .chain(self.appearance.deadline())
            .chain(self.watermark_remote.deadline())
            .chain(self.workflow_reap_deadline())
            .chain(self.input_jobs.deadline())
            .chain(self.live_freeze_reap_deadline())
            .chain(self.file_import_reap_deadline())
            .chain(self.retired_edits.deadline())
            .chain(self.frozen_library.borrow().workers.deadline())
            .chain(
                self.history_window
                    .as_ref()
                    .and_then(|window| window.deadline()),
            )
            .chain(self.documents.iter().flat_map(|doc| {
                [
                    doc.state.pin_print_worker.deadline(),
                    doc.state.loom_mcp_worker.deadline(),
                    doc.state.pin_ai_spatial.borrow().deadline(),
                ]
                .into_iter()
                .flatten()
            }))
            .chain(self.local_arts.deadline())
            .chain(self.local_loom.deadline())
            .chain(self.loom_compute.deadline())
            .chain(self.authorization.borrow().ai_gate.deadline())
            .chain(self.authorization.borrow().targets.next)
            .chain(
                self.authorization
                    .borrow()
                    .share_decode
                    .as_ref()
                    .and_then(|decoder| decoder.deadline()),
            )
            .chain(self.live_visibility.deadline())
            .min();
        // Do not modify the session collection or reap tasks before this call returns; handle owners remain alive throughout.
        super::super::session_end::with_query(
            &self.session_end,
            || self.session_end_ready(),
            || wait::next_until(&handles[..count], message, deadline),
        )
    }

    fn file_import_reap_deadline(&self) -> Option<std::time::Instant> {
        // Neither import owner polls during modal intervals; do not schedule periodic wakeups that cannot be consumed.
        if self.modals.blocked() {
            return None;
        }
        self.naming_import_job
            .as_ref()
            .and_then(|pending| pending.deadline())
            .into_iter()
            .chain(
                self.parameter_file_job
                    .as_ref()
                    .and_then(|job| job.deadline()),
            )
            .min()
    }

    pub(super) fn save_reap_deadline(&self) -> Option<std::time::Instant> {
        // Outer commits are modal-gated. Gallery menus settle independently and resume through the existing lifecycle timer.
        if self.modals.blocked() {
            return None;
        }
        self.save_job.as_ref()?.1.deadline()
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "application_live_tests.rs"]
mod tests;
