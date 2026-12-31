//! Report and settle through the same pinned Device transport used by locale and shortcuts.
use super::*;
use crate::desktop::paired_watermark::{
    profile, Delivery, Exchange, Outcome, Snapshot, MAX_JSON, PROTOCOL,
};
use serde::Serialize;
use std::path::Path;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "loom_watermark_joint.rs"]
mod tests;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    protocol: &'static str,
    receiver_id: &'a str,
    receiver_generation: Option<&'a str>,
    snapshot: Option<&'a Snapshot>,
    result: Option<&'a Outcome>,
}

impl Control<'_> {
    pub(crate) fn exchange_watermark(
        &self,
        loom: &str,
        receiver: &str,
        root: &Path,
        revision_key: &ring::hmac::Key,
        previous: Exchange,
    ) -> Result<Exchange, Error> {
        let current;
        let (snapshot, result) = if let Some((result, snapshot)) = &previous.completed {
            (snapshot.as_ref(), Some(result))
        } else {
            current = profile::read(root, revision_key).ok();
            (current.as_ref(), None)
        };
        let report = Report {
            protocol: PROTOCOL,
            receiver_id: receiver,
            receiver_generation: previous.generation.as_deref(),
            snapshot,
            result,
        };
        let body = serde_json::to_vec(&report).map_err(|_| Error::Input)?;
        if body.len() > MAX_JSON {
            return Err(Error::Input);
        }
        let started = Instant::now();
        let bytes = self.send_limited(
            "POST",
            "/v1/otter/watermark-report",
            &body,
            Duration::from_secs(5),
            MAX_JSON,
        )?;
        let delivery = Delivery::parse(
            &bytes,
            loom,
            self.session.device_id(),
            report.receiver_generation,
        )
        .ok_or(Error::Input)?;
        let mut next = Exchange {
            generation: Some(delivery.receiver_generation),
            completed: None,
        };
        // A retry only settles the preceding write. Read the actual profile again
        // before considering any successor, even if the server offered one here.
        if result.is_some() {
            return Ok(next);
        }
        if let Some(intent) = delivery.request {
            let deadline = started + Duration::from_millis(intent.valid_for_ms);
            let authorize = || {
                Instant::now() < deadline
                    && !self.cancel.is_stopped()
                    && now()
                        .is_ok_and(|at| self.session.token_for(self.client.origin(), at).is_ok())
            };
            let applied = profile::write(
                root,
                revision_key,
                &intent.expected_revision,
                intent.mark,
                authorize,
            );
            let (status, revision, snapshot) = match applied {
                Ok(snapshot) => ("applied", Some(snapshot.revision.clone()), Some(snapshot)),
                Err(error) => {
                    let status = match error {
                        profile::Failure::Conflict => "conflict",
                        profile::Failure::Rejected => "rejected",
                    };
                    (
                        status,
                        None,
                        (!self.cancel.is_stopped())
                            .then(|| profile::read(root, revision_key).ok())
                            .flatten(),
                    )
                }
            };
            next.completed = Some((
                Outcome {
                    request_id: intent.request_id,
                    status,
                    applied_revision: revision,
                },
                snapshot,
            ));
        }
        Ok(next)
    }
}
