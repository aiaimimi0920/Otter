//! Package state does not own the relay. Preserve a healthy executor on
//! transfer failures; only a confirmed idle drain permits replacing it.
use super::{Duration, Instant, Node, Package, Path, Reply, Result, Runtime, Store, INVALID};
use base64::{engine::general_purpose::STANDARD, Engine};

const UNAVAILABLE: &str = "orch_package_unavailable";

impl Runtime {
    pub(super) fn select_batch(&mut self, reply: &mut Reply) {
        if reply.batch == self.batch {
            return;
        }
        self.batch = reply.batch.take();
        self.pending = None;
        // A chunk, even for the same hash, answers the previous batch's offset.
        reply.chunk = None;
        self.upgrade = None;
        self.failure = None;
        self.restored = false;
        self.retries = 0;
        self.retry_at = None;
        // An outstanding drain cannot be retracted. Accept its receipt but
        // never use it as authorization to launch the superseded candidate.
    }

    pub(super) fn drained(&mut self) {
        self.active = None;
        self.ready = false;
        self.herdr = false;
        self.reset = true;
        self.drain = None;
        self.upgrade = None;
        // Closing the previous job may block. Reconfirm the grant, batch and
        // offer on the next poll, then reopen the verified cache, not a stale pin.
        self.failure = None;
        self.retry_at = None;
        self.restored = false;
    }

    pub(super) fn record_failure(&mut self, why: &'static str) {
        self.failure = Some(why);
        self.retry_at = None;
        // Loom owns download retries. Locally retry only transient failures,
        // never signature/digest/rollback rejection or uncertain frame writes.
        if self.retries < 2
            && matches!(
                why,
                "orch_cache_unavailable" | "orch_otter_tunnel_closed" | "orch_welcome_timeout"
            )
        {
            self.retries += 1;
            self.retry_at = Some(Instant::now() + Duration::from_secs(1 << self.retries));
        }
    }

    pub(super) fn rollback(
        &mut self,
        why: &'static str,
        valid: &dyn Fn() -> Result<()>,
    ) -> Result<Option<Package>> {
        self.pending = None;
        self.upgrade = None;
        self.record_failure(why);
        if self.ready {
            return Ok(None);
        }
        let failed = self.active.take().map(|(_, p)| p.manifest.sha256.clone());
        self.reset = true;
        self.drain = None;
        valid()?;
        if self.restored {
            return Ok(None);
        }
        let Some(store) = &self.store else {
            return Ok(None);
        };
        let fallback = store
            .recover()?
            .filter(|p| Some(&p.manifest.sha256) != failed.as_ref());
        valid()?;
        self.restored = fallback.is_some();
        Ok(fallback)
    }

    pub(super) fn receive(
        &mut self,
        profile: &Path,
        publisher: &str,
        r: Reply,
        valid: &dyn Fn() -> Result<()>,
    ) -> Result<Option<Package>> {
        // Give a connecting candidate (including a fallback) its own health
        // result before processing another package, without stalling the tunnel.
        if self.active.is_some() && !self.ready {
            return Ok(None);
        }
        if let Some(why) = self.failure {
            let available = why == UNAVAILABLE && r.manifest.is_some();
            if !available && self.retry_at.is_none_or(|t| Instant::now() < t) {
                return Ok(None);
            }
            self.retry_at = None;
            self.failure = None;
            self.restored = false;
        }
        if r.manifest.is_none() && r.package_error.is_none() {
            return Ok(None);
        }
        valid()?;
        // An enabled reply can report a failed update before the first offer
        // after restart. Open the locally pinned store for recovery in that case.
        if self.store.is_none() {
            self.store = Some(Store::open(profile, publisher)?);
        }
        if r.package_error.is_some() {
            return Err(UNAVAILABLE);
        }
        let offer = r.manifest.ok_or(INVALID)?;
        if self
            .active
            .as_ref()
            .is_some_and(|(_, p)| p.manifest == offer)
            || self.upgrade.as_ref().is_some_and(|p| p.manifest == offer)
        {
            return Ok(None);
        }
        let store = self.store.as_mut().ok_or(INVALID)?;
        if self.pending.as_ref().is_none_or(|(m, _)| m != &offer) {
            let offset = store.begin(&offer)?;
            self.pending = Some((offer.clone(), offset));
        }
        let (_, next) = self.pending.as_mut().ok_or(INVALID)?;
        if let Some(chunk) = r.chunk {
            let data = STANDARD.decode(chunk.data).map_err(|_| INVALID)?;
            if chunk.offset != *next || data.len() as u64 != (offer.size - *next).min(384 * 1024) {
                return Err(INVALID);
            }
            valid()?;
            *next = store.append(chunk.offset, &data)?;
        }
        if *next != offer.size {
            return Ok(None);
        }
        valid()?;
        let pkg = store.finish()?;
        self.pending = None;
        valid()?;
        if self.active.is_some() {
            Node::probe(&pkg, valid)?;
            self.upgrade = Some(pkg);
            Ok(None)
        } else {
            Ok(Some(pkg))
        }
    }
}
