//! Rotate only between polls. A local stop must cancel even an HTTP request
//! still borrowing the previous grant. No token is copied out of a Lease.
use super::{Lease, Result, INACTIVE};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) struct Chain(Mutex<Slots>);
struct Slots {
    current: Arc<Lease>,
    pending: Option<Lease>,
}

impl Chain {
    pub fn new(lease: Lease) -> Self {
        Self(Mutex::new(Slots {
            current: Arc::new(lease),
            pending: None,
        }))
    }

    // Only desktop's existing, scope-matched session owner can enqueue a grant.
    pub fn renew(&self, next: Lease) -> bool {
        let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let last = slots.pending.as_ref().unwrap_or(&slots.current);
        if slots.current.is_revoked()
            || last.is_revoked()
            || next.is_revoked()
            || next.device_id() != last.device_id()
            || next.expires_at_ms() <= last.expires_at_ms()
        {
            return false;
        }
        slots.pending = Some(next);
        true
    }

    // Called only by the serial worker, never by the UI while a request is in flight.
    pub fn current(&self, origin: &str) -> Result<Arc<Lease>> {
        let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| INACTIVE)?
            .as_millis()
            .try_into()
            .map_err(|_| INACTIVE)?;
        slots.current.validate(origin, now).map_err(|_| INACTIVE)?;
        if let Some(next) = slots.pending.take() {
            next.validate(origin, now).map_err(|_| INACTIVE)?;
            slots.current = Arc::new(next);
        }
        Ok(slots.current.clone())
    }

    pub fn wait(&self, duration: Duration) {
        let active = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .clone();
        active.wait(duration);
    }

    pub fn revoke(&self) {
        let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slots.current.revoke();
        slots.pending = None;
    }
}
