//! Recycle pruning and queued library clears triggered by loading/settings updates; share the
//! existing save slot when idle, report failures once, and never retry in a loop.
use super::*;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_recycle_maintenance_smoke.rs"]
pub(in crate::desktop::application) mod smoke;
impl Application {
    pub(in crate::desktop::application) fn schedule_recycle_maintenance(&mut self) {
        self.recycle_maintenance_pending = true;
        (self.execution_wake.callback())();
    }
    pub(in crate::desktop::application) fn schedule_library_clear(
        &mut self,
        kind: crate::session_library::Kind,
    ) {
        use crate::session_library::Kind;
        let already = self.pending_library_clears.iter().any(|k| {
            matches!(
                (k, kind),
                (Kind::RecycleBin, Kind::RecycleBin)
                    | (Kind::ReferenceLibrary, Kind::ReferenceLibrary)
            )
        });
        if !already {
            self.pending_library_clears.push_back(kind);
        }
        (self.execution_wake.callback())();
    }
    pub(in crate::desktop::application) unsafe fn start_recycle_maintenance(
        &mut self,
    ) -> Result<()> {
        if (!self.recycle_maintenance_pending && self.pending_library_clears.is_empty())
            || self.save_job.is_some()
            || self.restore_job.is_some()
            || self.modals.blocked()
            || self.exit_requested.get()
        {
            return Ok(());
        }
        // During editing/execution, wait for the next normal message to make progress; add no timers or background polling.
        let Ok(receipt) = self.capture_session_receipt() else {
            return Ok(());
        };
        let source = receipt.original().clone();
        if let Some(kind) = self.pending_library_clears.pop_front() {
            let job = save_snapshot::job::Job::start_library_clear(
                source,
                kind,
                self.execution_wake.callback(),
            )
            .map_err(|error| Error::new(E_FAIL, format!("Cannot start library clear: {error}")))?;
            self.save_job = Some((receipt, job));
            self.sync_frozen_menu();
            return Ok(());
        }
        self.recycle_maintenance_pending = false;
        let policy = self.recycle_policy;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|duration| i64::try_from(duration.as_millis()).ok())
            .ok_or_else(|| Error::new(E_FAIL, "Invalid recycle maintenance clock"))?;
        let job = save_snapshot::job::Job::start_prune(
            source,
            policy,
            now_ms,
            self.execution_wake.callback(),
        )
        .map_err(|error| {
            Error::new(E_FAIL, format!("Cannot start recycle maintenance: {error}"))
        })?;
        self.save_job = Some((receipt, job));
        self.sync_frozen_menu();
        Ok(())
    }
}
