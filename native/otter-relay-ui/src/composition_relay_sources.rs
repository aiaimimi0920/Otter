//! Ordinary Sources share four remote slots, encoding budgets, and exit waits; stopped but unjoined sources still occupy their identities.
use super::*;
use crate::{
    live_relay_http::source::Publication,
    live_relay_source_runtime::{Outcome, Runtime, Status},
    workspace_id::UnitId,
};
pub struct SourceCapture {
    pub publication: Publication,
    pub consumer: crate::live_frames::Consumer<crate::live_texture::Texture>,
    pub interaction: Option<Arc<crate::live_relay_source_runtime::Interaction>>,
    pub observation: Option<Arc<crate::live_relay_source_runtime::Observation>>,
}
pub(super) struct SourceEntry {
    origin: String,
    unit: UnitId,
    identity: Arc<()>,
    #[cfg(any(test, feature = "test-support"))]
    session: String,
    runtime: Runtime,
}
pub struct SourceEvent {
    pub unit: UnitId,
    pub identity: Arc<()>,
    pub outcome: Outcome,
}
impl Sessions {
    pub fn start_source(
        &mut self,
        config: Config,
        lease: Lease,
        unit: UnitId,
        identity: Arc<()>,
        capture: SourceCapture,
    ) -> io::Result<()> {
        if self.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if self
            .sources
            .iter()
            .any(|entry| entry.unit == unit || Arc::ptr_eq(&entry.identity, &identity))
        {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if self.occupied() >= MAX_SESSIONS {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.sources.try_reserve(1).map_err(io::Error::other)?;
        let origin = config.origin().into();
        #[cfg(any(test, feature = "test-support"))]
        let session = capture.publication.session().to_owned();
        let runtime = Runtime::start_with_observation(
            config,
            lease,
            capture.publication,
            capture.consumer,
            viewers::encoded_budget(),
            capture.interaction,
            capture.observation,
        )?;
        self.sources.push(SourceEntry {
            origin,
            unit,
            identity,
            #[cfg(any(test, feature = "test-support"))]
            session,
            runtime,
        });
        Ok(())
    }
    pub fn source_status(&self, identity: &Arc<()>) -> Option<Status> {
        self.sources
            .iter()
            .find(|entry| Arc::ptr_eq(&entry.identity, identity))
            .map(|entry| entry.runtime.status())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_disconnect_source(&self, identity: &Arc<()>) -> bool {
        self.sources
            .iter()
            .find(|e| Arc::ptr_eq(&e.identity, identity))
            .is_some_and(|e| e.runtime.test_disconnect_media())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_disconnect_source_control(&self, identity: &Arc<()>) -> bool {
        self.sources
            .iter()
            .find(|e| Arc::ptr_eq(&e.identity, identity))
            .is_some_and(|e| e.runtime.test_disconnect_control())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn source_session(&self, identity: &Arc<()>) -> Option<&str> {
        self.sources
            .iter()
            .find(|entry| Arc::ptr_eq(&entry.identity, identity))
            .map(|entry| entry.session.as_str())
    }
    pub fn cancel_sources(&self, mut keep: impl FnMut(&str, &UnitId, &Arc<()>) -> bool) {
        for entry in &self.sources {
            if !keep(&entry.origin, &entry.unit, &entry.identity) {
                entry.runtime.request_stop();
            }
        }
    }
    pub fn stop_source(&self, identity: &Arc<()>) -> bool {
        let Some(entry) = self
            .sources
            .iter()
            .find(|entry| Arc::ptr_eq(&entry.identity, identity))
        else {
            return false;
        };
        entry.runtime.request_stop();
        true
    }
    pub fn poll_sources(&mut self) -> Vec<SourceEvent> {
        let mut result = Vec::new();
        let mut index = 0;
        while index < self.sources.len() {
            if let Some(outcome) = self.sources[index].runtime.try_join() {
                let entry = self.sources.swap_remove(index);
                result.push(SourceEvent {
                    unit: entry.unit,
                    identity: entry.identity,
                    outcome,
                });
            } else {
                index += 1;
            }
        }
        result
    }
    pub(super) fn source_handles(&self) -> impl Iterator<Item = BorrowedHandle<'_>> {
        self.sources
            .iter()
            .flat_map(|entry| entry.runtime.wait_handles())
    }
}
