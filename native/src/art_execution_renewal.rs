//! Rotate an online permit only while its predecessor is still valid. The
//! signed replacement may change the ticket identity and clocks, not its scope.
use super::*;

impl Permit {
    pub(crate) fn online_source_digest(&self) -> Option<&str> {
        (self.envelope.is_some() && self.grant.offline_until_ms == 0)
            .then_some(self.grant.source.digest.as_str())
    }

    pub(crate) fn replace_online(
        &mut self,
        envelope: Envelope,
        package_grant: &Grant,
        issuer: Issuer<'_>,
        now: u64,
        session_expiry: u64,
        stopped: bool,
    ) -> Result<(), Error> {
        let bytes = otter_core::json_utf8::to_vec(&envelope).map_err(|_| Error::Wire)?;
        if bytes.len() > wire::MAX_ENVELOPE {
            return Err(Error::Limit);
        }
        let payload = envelope_payload(&envelope, issuer, wire::DOMAIN)?;
        let next: Grant = crate::json_utf8::from_slice(&payload).map_err(|_| Error::Wire)?;
        let binding = self.grant.binding.clone();
        let old = self.authorize(&binding, now, true, stopped)?;
        if &next != package_grant || old.offline_until_ms != 0 || next.offline_until_ms != 0 {
            return Err(Error::Scope);
        }
        if !identifier(&next.grant_id)
            || next.grant_id == old.grant_id
            || next.issued_at_ms < old.issued_at_ms
            || next.issued_at_ms > now
            || next.expires_at_ms <= now
            || next.expires_at_ms < old.expires_at_ms
            || next.expires_at_ms > session_expiry
            || next.expires_at_ms - next.issued_at_ms > 300_000
        {
            return Err(Error::Time);
        }
        let mut expected = old.clone();
        expected.grant_id = next.grant_id.clone();
        expected.issued_at_ms = next.issued_at_ms;
        expected.expires_at_ms = next.expires_at_ms;
        if next != expected {
            return Err(Error::Scope);
        }
        // A cap at the consent/session deadline is not a renewal. Keep the
        // original monotonic deadline; do not extend it by re-admitting.
        if next.expires_at_ms > old.expires_at_ms {
            let mut successor = Self::from_grant(next, now);
            successor.envelope = Some(envelope);
            *self = successor;
        }
        Ok(())
    }
}
