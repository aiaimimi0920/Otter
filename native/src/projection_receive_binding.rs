//! Persistent association between receive intent/local Unit; local metadata is neither remote authorization nor displayed proof.
use super::{accept::Verified, envelope, journal::Ticket, receive_route, Envelope, Error};
use serde::Serialize;

#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    role: String,
    local_unit_id: String,
    envelope: Envelope,
    revision: u64,
    digest: String,
    linked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stopped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_reason: Option<StopReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_pixels: Option<source::Proof>,
    otter_native_receive: Intent,
    #[serde(skip_serializing_if = "Option::is_none")]
    offline_transport: Option<receive_route::Transport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shared_transport: Option<receive_route::Transport>,
}
otter_core::impl_json_object! {
    for Binding (deny_unknown) {
        req "role" => role: String,
        req "localUnitId" => local_unit_id: String,
        req "envelope" => envelope: Envelope,
        req "revision" => revision: u64,
        req "digest" => digest: String,
        req "linked" => linked: bool,
        def "stopped" => stopped: bool,
        def "stopReason" => stop_reason: Option<StopReason>,
        def "sourcePixels" => source_pixels: Option<source::Proof>,
        req "otterNativeReceive" => otter_native_receive: Intent,
        def "offlineTransport" => offline_transport: Option<receive_route::Transport> [with receive_route::some],
        def "sharedTransport" => shared_transport: Option<receive_route::Transport> [with receive_route::some],
    }
}
#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Intent {
    intent_id: String,
    device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer_id: Option<String>,
}
otter_core::impl_json_object! {
    for Intent (deny_unknown) {
        req "intentId" => intent_id: String,
        req "deviceId" => device_id: String,
        def "peerId" => peer_id: Option<String> [with receive_route::some],
    }
}
impl Binding {
    pub(crate) fn stopped(&self) -> bool {
        self.stopped
    }
    pub(crate) fn stop(&self, reason: StopReason) -> Self {
        let mut next = self.clone();
        next.stopped = true;
        next.stop_reason = Some(reason);
        next
    }
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    pub(crate) fn digest(&self) -> &str {
        &self.digest
    }
    pub(crate) fn unit(&self) -> &str {
        &self.local_unit_id
    }
    pub(crate) fn new(value: &Verified, ticket: &Ticket) -> Result<Self, Error> {
        Self::new_cancellable(
            value,
            ticket,
            crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
        )
    }
    pub(crate) fn new_cancellable(
        value: &Verified,
        ticket: &Ticket,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        let binding = Self {
            role: "receiver".into(),
            local_unit_id: value.unit().into(),
            envelope: value.envelope().clone(),
            revision: value.revision(),
            digest: value.digest().into(),
            linked: true,
            stopped: false,
            stop_reason: None,
            source_pixels: Some(
                source::Proof::capture(value.image(), cancelled).ok_or(Error::Snapshot)?,
            ),
            otter_native_receive: Intent {
                intent_id: ticket.intent_id().into(),
                device_id: ticket.device().into(),
                peer_id: ticket.invitation().peer_id().map(str::to_owned),
            },
            offline_transport: ticket
                .invitation()
                .peer_id()
                .map(|_| receive_route::Transport {
                    origin: ticket.origin().into(),
                }),
            shared_transport: ticket
                .invitation()
                .shared_origin
                .map(|origin| receive_route::Transport { origin }),
        };
        if value.intent_id.as_deref() != Some(ticket.intent_id())
            || value.device() != ticket.device()
            || !binding.matches_ticket(ticket)
        {
            return Err(Error::Response);
        }
        Ok(binding)
    }
    pub(crate) fn valid(&self, unit: &str) -> bool {
        self.envelope.validate(self.envelope.origin()).is_ok()
            && self.role == "receiver"
            && self.linked
            && self.local_unit_id == unit
            && unit == format!("delivery-{}", &self.envelope.projection_id()[11..])
            && (self.envelope.source_revision()..=envelope::MAX_REVISION).contains(&self.revision)
            && envelope::digest(&self.digest)
            && envelope::identifier(&self.otter_native_receive.device_id)
            && super::journal::record_intent_id(&self.otter_native_receive.intent_id)
            && self.shared_transport.as_ref().is_none_or(|route| {
                self.offline_transport.is_none()
                    && envelope::canonical_origin(&route.origin).as_ref() == Ok(&route.origin)
            })
            && match (&self.offline_transport, &self.otter_native_receive.peer_id) {
                (None, None) => true,
                (Some(route), Some(peer)) => {
                    receive_route::Offline::new(&route.origin, peer).is_ok()
                }
                _ => false,
            }
    }
    pub(crate) fn matches_ticket(&self, ticket: &Ticket) -> bool {
        self.valid(ticket.unit())
            && &self.envelope == ticket.envelope()
            && self.otter_native_receive.device_id == ticket.device()
            && self.otter_native_receive.intent_id == ticket.intent_id()
            && self.revision >= ticket.invitation().revision()
            && self
                .offline_transport
                .as_ref()
                .map(|route| route.origin.as_str())
                == ticket.invitation().peer_id().map(|_| ticket.origin())
            && self.otter_native_receive.peer_id.as_deref() == ticket.invitation().peer_id()
            && self.shared_transport.as_ref().map(|route| &route.origin)
                == ticket.invitation().shared_origin.as_ref()
    }
}
#[path = "projection_receive_checkpoint.rs"]
pub mod checkpoint;
#[path = "projection_binding_source.rs"]
mod source;

/// Retain only contractual terminal short codes, never arbitrary server error bodies/credentials.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    ProjectionUnlinked,
    ProjectionInvitationExpired,
    ProjectionSourceRevoked,
    ProjectionAccessDenied,
    ProjectionNotFound,
    ProjectionSourceMismatch,
    ProjectionRejected,
    ProjectionPeerRevoked,
}
otter_core::impl_json_enum! {
    for StopReason {
        "projection_unlinked" => ProjectionUnlinked,
        "projection_invitation_expired" => ProjectionInvitationExpired,
        "projection_source_revoked" => ProjectionSourceRevoked,
        "projection_access_denied" => ProjectionAccessDenied,
        "projection_not_found" => ProjectionNotFound,
        "projection_source_mismatch" => ProjectionSourceMismatch,
        "projection_rejected" => ProjectionRejected,
        "projection_peer_revoked" => ProjectionPeerRevoked,
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "projection_receive_binding_tests.rs"]
mod tests;
