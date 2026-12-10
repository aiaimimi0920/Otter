//! Live-to-static commit: retain the original session during readback and stop the source only after static-document preparation/registration succeeds.
use super::*;
#[path = "live_freeze_job.rs"]
mod job;
#[cfg(test)]
#[path = "application_live_freeze_tests.rs"]
pub(in crate::desktop::application) mod tests;
pub(in crate::desktop::application) struct Pending {
    unit: crate::workspace_id::UnitId,
    source: crate::session_source::Source,
    job: job::Job,
    pin_key: Option<(usize, isize, [u8; 256])>,
}
impl Application {
    pub(in crate::desktop::application) fn cancel_live_freeze(&self) {
        if let Some(pending) = &self.live_freeze_job {
            pending.job.cancel();
        }
    }

    pub(super) fn live_freeze_reap_deadline(&self) -> Option<std::time::Instant> {
        if self.modals.blocked() || self.automatic_save_pending() {
            return None;
        }
        self.live_freeze_job.as_ref()?.job.deadline()
    }

    pub(super) unsafe fn process_live_freeze(&mut self, visible: bool) -> Result<()> {
        if self.modals.blocked() || self.automatic_save_pending() {
            return Ok(());
        }
        let busy = self.live_freeze_job.is_some();
        if let Some(result) = self
            .live_freeze_job
            .as_mut()
            .and_then(|pending| pending.job.poll())
        {
            let pending = self.live_freeze_job.take().expect("ready freeze owner");
            // Wake only when returning the single slot; other Live intents remain in their original windows, without busy polling.
            PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0))?;
            if pending.job.cancelled() {
                return Ok(());
            }
            let pin = result.map_err(|error| Error::new(E_FAIL, error))?;
            if let Some(key) = pending.pin_key {
                self.commit_live_pin(pending.unit, pending.source, pin, key, visible)?;
            } else {
                self.commit_live_freeze(pending.unit, pending.source, pin, visible)?;
            }
        }
        if busy
            || self
                .save_job
                .as_ref()
                .is_some_and(|(_, job)| job.recycle_unit().is_some())
        {
            return Ok(());
        }
        // A destructive read can collect only one item; never collect first and discover afterward that the worker is busy.
        let Some((unit, pin_key)) = self.live_sessions.iter().find_map(|session| {
            if session.take_freeze_request() {
                Some((session.unit_id().clone(), None))
            } else {
                session
                    .take_pin_request()
                    .map(|key| (session.unit_id().clone(), Some(key)))
            }
        }) else {
            return Ok(());
        };
        if self.save_job.is_some() || self.restore_job.is_some() || self.exit_requested.get() {
            return Err(Error::new(E_ABORT, "Workspace is busy during Live freeze"));
        }
        let session = self
            .live_sessions
            .iter()
            .find(|session| {
                session.unit_id() == &unit
                    && session.is_alive()
                    && session.belongs_to(&self.workspace)
            })
            .ok_or_else(|| Error::new(E_ABORT, "Live freeze requester closed"))?;
        let frame = session
            .snapshot_frame()?
            .ok_or_else(|| Error::new(E_ABORT, "Live has no current frame"))?;
        let source = self
            .restored_session
            .as_ref()
            .ok_or_else(|| Error::new(E_ABORT, "Workspace source missing"))?
            .original
            .clone();
        let job = job::Job::start(
            frame,
            session.pin_snapshot(),
            self.execution_wake.callback(),
        )
        .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        self.live_freeze_job = Some(Pending {
            unit,
            source,
            job,
            pin_key,
        });
        Ok(())
    }
    unsafe fn commit_live_freeze(
        &mut self,
        unit: crate::workspace_id::UnitId,
        source: crate::session_source::Source,
        pin: crate::desktop::open_image::PreparedDocument,
        visible: bool,
    ) -> Result<()> {
        if self.exit_requested.get()
            || self.save_job.is_some()
            || self.restore_job.is_some()
            || !self
                .restored_session
                .as_ref()
                .is_some_and(|record| record.original.same_storage(&source))
            || !self.live_sessions.iter().any(|session| {
                session.unit_id() == &unit
                    && session.is_alive()
                    && session.belongs_to(&self.workspace)
            })
        {
            return Err(Error::new(
                E_ABORT,
                "Live freeze origin or workspace changed",
            ));
        }
        let id = unit.clone();
        let size = [pin.image.width, pin.image.height];
        let session = self
            .live_sessions
            .iter()
            .find(|session| session.unit_id() == &unit)
            .ok_or_else(|| Error::new(E_ABORT, "Live freeze origin closed"))?;
        let frame = session.freeze_rect(size)?;
        let opacity = session
            .opacity()
            .ok_or_else(|| Error::new(E_ABORT, "Live freeze opacity owner closed"))?;
        // Transfer the registered Live identity to Document, without duplicate add_units or first deleting its links/groups.
        if !self.workspace.contains(&id) || self.documents.iter().any(|doc| doc.state.unit_id == id)
        {
            return Err(Error::new(
                E_ABORT,
                "Live freeze identity is missing or already owned",
            ));
        }
        self.documents
            .try_reserve(1)
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot reserve frozen document"))?;
        self.capture_windows
            .borrow_mut()
            .try_reserve(2)
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot reserve frozen capture registry"))?;
        let topology = self.workspace.topology_stamp();
        let mut state = State::from_prepared(pin)?;
        {
            let mut canvas = state.canvas.borrow_mut();
            canvas.bind_live_naming(session.naming.clone());
            canvas.normal_opacity = opacity;
            canvas.window_opacity = opacity;
        }
        state.unit_id = id.clone();
        *state.execution_results.borrow_mut() =
            crate::desktop::loom_result_state::Results::new(id.clone());
        let document = self.prepare_window_at(state, visible, frame)?;
        if self.exit_requested.get()
            || self.save_job.is_some()
            || self.restore_job.is_some()
            || !topology.matches(&self.workspace)
            || !self.live_sessions.iter().any(|session| {
                session.unit_id() == &id
                    && session.is_alive()
                    && session.belongs_to(&self.workspace)
                    && session.opacity() == Some(opacity)
                    && session
                        .freeze_rect(size)
                        .is_ok_and(|current| current == frame)
            })
            || !self
                .restored_session
                .as_ref()
                .is_some_and(|record| record.original.same_storage(&source))
        {
            return Err(Error::new(
                E_ABORT,
                "Live freeze origin changed during window preparation",
            ));
        }
        self.documents.push(document);
        if let Some(session) = self
            .live_sessions
            .iter_mut()
            .find(|session| session.unit_id() == &unit)
        {
            session.stop();
        }
        self.sync_capture_windows();
        self.sync_groups();
        if visible {
            let document = self.documents.last().unwrap();
            if !document.state.group_hidden.get() {
                let _ = ShowWindow(document.window.0, SW_SHOWNORMAL);
                let _ = ShowWindow(document.panel.0, SW_SHOWNOACTIVATE);
            }
        }
        self.saved_state = None;
        Ok(())
    }
}
