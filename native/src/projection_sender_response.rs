//! Sender responses validate original signed identity/target/monotonic version; collaborative documents bind matching digest/dimensions but remain explicitly rejected by ordinary sending.
use super::*;
use serde_json::value::RawValue;
struct Wire<'a> {
    envelope: &'a RawValue,
    revision: u64,
    digest: &'a str,
    linked: bool,
    receiver_device_id: Option<&'a str>,
    receiver_unit_id: Option<&'a str>,
    delivery: Option<Delivery<'a>>,
    snapshot: Option<snapshot::Wire<'a>>,
    editing: Option<&'a RawValue>,
    route: Option<&'a RawValue>,
    peer_id: Option<&'a RawValue>,
    offline_transport: Option<&'a RawValue>,
}
otter_core::impl_json_object! {
    for Wire<'a> (allow_unknown) {
        req "envelope" => envelope: &'a RawValue,
        req "revision" => revision: u64,
        req "digest" => digest: &'a str,
        req "linked" => linked: bool,
        def "receiverDeviceId" => receiver_device_id: Option<&'a str>,
        def "receiverUnitId" => receiver_unit_id: Option<&'a str>,
        def "delivery" => delivery: Option<Delivery<'a>>,
        def "snapshot" => snapshot: Option<snapshot::Wire<'a>>,
        def "editing" => editing: Option<&'a RawValue>,
        def "route" => route: Option<&'a RawValue> [with route::present],
        def "peerId" => peer_id: Option<&'a RawValue> [with route::present],
        def "offlineTransport" => offline_transport: Option<&'a RawValue> [with route::present],
    }
}
struct Delivery<'a> {
    target_device_id: &'a str,
    status: Status,
}
otter_core::impl_json_object! {
    for Delivery<'a> (allow_unknown) {
        req "targetDeviceId" => target_device_id: &'a str,
        req "status" => status: Status,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    AwaitingConfirmation,
    Accepted,
    Displayed,
    Rejected,
}
otter_core::impl_json_enum! {
    for Status {
        "awaiting_confirmation" => AwaitingConfirmation,
        "accepted" => Accepted,
        "displayed" => Displayed,
        "rejected" => Rejected,
    }
}
pub struct Response {
    revision: u64,
    digest: String,
    receiver_device: Option<String>,
    receiver_unit: Option<String>,
    status: Status,
    editing: Option<crate::projection_edit::Document>,
}
impl Response {
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn receiver_device(&self) -> Option<&str> {
        self.receiver_device.as_deref()
    }
    pub fn receiver_unit(&self) -> Option<&str> {
        self.receiver_unit.as_deref()
    }
    pub fn status(&self) -> Status {
        self.status
    }
    pub(crate) fn editing(&self) -> Option<&crate::projection_edit::Document> {
        self.editing.as_ref()
    }
    pub(crate) fn parse(
        bytes: &[u8],
        intent: &Intent,
        created: bool,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        check(cancel)?;
        if bytes.len() > super::super::accept::MAX_RESPONSE {
            return Err(Error::Limit);
        }
        let wire: Wire<'_> = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Response)?;
        if wire.envelope.get().len() > 8192 {
            return Err(Error::Limit);
        }
        let envelope: Envelope =
            serde_json::from_str(wire.envelope.get()).map_err(|_| Error::Response)?;
        let status = match (intent.target(), &wire.delivery) {
            (Some(target), Some(delivery))
                if delivery.target_device_id == target
                    && wire.linked
                    && delivery.status != Status::Rejected
                    && (delivery.status == Status::AwaitingConfirmation)
                        == wire.receiver_device_id.is_none() =>
            {
                delivery.status
            }
            (None, None) if wire.linked => {
                if wire.receiver_device_id.is_some() {
                    Status::Accepted
                } else {
                    Status::AwaitingConfirmation
                }
            }
            _ => return Err(Error::Response),
        };
        if &envelope != intent.envelope()
            || (envelope.snapshot_only() && (wire.revision != 1 || wire.editing.is_some()))
            || !intent.response_route(wire.route, wire.peer_id)
            || wire.offline_transport.is_some()
            || !(envelope.source_revision()..=super::super::envelope::MAX_REVISION)
                .contains(&wire.revision)
            || !super::super::envelope::digest(wire.digest)
            || (wire.revision == envelope.source_revision() && wire.digest != intent.digest())
            || (created
                && (wire.revision != envelope.source_revision() || wire.digest != intent.digest()))
            || wire.receiver_device_id.is_some() != wire.receiver_unit_id.is_some()
            || wire.receiver_device_id.is_some_and(|id| {
                !super::super::envelope::identifier(id)
                    || intent.receiver().is_some_and(|expected| id != expected)
            })
            || wire
                .receiver_unit_id
                .is_some_and(|id| !super::super::envelope::identifier(id))
        {
            return Err(Error::Response);
        }
        let editing = wire
            .editing
            .map(|raw| {
                crate::projection_edit::Document::parse(raw.get().as_bytes())
                    .map_err(|_| Error::Response)
            })
            .transpose()?;
        if editing
            .as_ref()
            .is_some_and(|doc| doc.basis().digest() != wire.digest)
        {
            return Err(Error::Response);
        }
        if let Some(snapshot) = wire.snapshot {
            let checked = snapshot::Snapshot::decode(snapshot, cancel)?;
            if checked.digest != wire.digest
                || editing
                    .as_ref()
                    .is_some_and(|doc| doc.basis().size() != (checked.width, checked.height))
            {
                return Err(Error::Snapshot);
            }
        }
        check(cancel)?;
        Ok(Self {
            revision: wire.revision,
            digest: wire.digest.into(),
            receiver_device: wire.receiver_device_id.map(str::to_owned),
            receiver_unit: wire.receiver_unit_id.map(str::to_owned),
            status,
            editing,
        })
    }
}
impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectionSenderResponse")
            .field("revision", &self.revision)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "projection_sender_response_tests.rs"]
mod tests;
