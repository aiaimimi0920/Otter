//! Correlated accept responses/inline PNGs; borrowed wire decoding, with original compressed bytes/pixels under shared budgets.
use super::{envelope, receive_route, Envelope, Error, Invitation};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};

pub const MAX_RESPONSE: usize = 6 * 1024 * 1024;
pub const MAX_PNG: usize = 4 * 1024 * 1024;
pub const MAX_PIXELS: u64 = 16_777_216;

pub struct Received {
    envelope: Envelope,
    revision: u64,
    digest: String,
    unit: String,
    device: String,
    width: u32,
    height: u32,
    png: crate::pixels::Pixels,
    offline: Option<receive_route::Offline>,
    editing: Option<crate::projection_edit::Document>,
}
pub struct Verified {
    pub(super) received: Received,
    pub(super) image: crate::image_decode::Image,
    pub(super) intent_id: Option<String>,
}
#[path = "projection_receive_edit.rs"]
mod edit;
#[path = "projection_receive_session.rs"]
mod session;
struct Wire<'a> {
    envelope: Envelope,
    revision: u64,
    digest: String,
    width: u32,
    height: u32,
    linked: bool,
    receiver_device_id: String,
    receiver_unit_id: String,
    snapshot: Option<Snapshot<'a>>,
    editing: Option<&'a serde_json::value::RawValue>,
    route: Option<&'a serde_json::value::RawValue>,
    peer_id: Option<&'a serde_json::value::RawValue>,
    offline_transport: Option<&'a serde_json::value::RawValue>,
    delivery: Option<&'a serde_json::value::RawValue>,
}
otter_core::impl_json_object! {
    for Wire<'a> (allow_unknown) {
        req "envelope" => envelope: Envelope,
        req "revision" => revision: u64,
        req "digest" => digest: String,
        req "width" => width: u32,
        req "height" => height: u32,
        req "linked" => linked: bool,
        req "receiverDeviceId" => receiver_device_id: String,
        req "receiverUnitId" => receiver_unit_id: String,
        def "snapshot" => snapshot: Option<Snapshot<'a>>,
        def "editing" => editing: Option<&'a serde_json::value::RawValue>,
        def "route" => route: Option<&'a serde_json::value::RawValue> [with receive_route::some],
        def "peerId" => peer_id: Option<&'a serde_json::value::RawValue> [with receive_route::some],
        def "offlineTransport" => offline_transport: Option<&'a serde_json::value::RawValue> [with receive_route::some],
        def "delivery" => delivery: Option<&'a serde_json::value::RawValue>,
    }
}
struct Snapshot<'a> {
    width: u32,
    height: u32,
    image_base64: &'a str,
}
otter_core::impl_json_object! {
    for Snapshot<'a> (allow_unknown) {
        req "width" => width: u32,
        req "height" => height: u32,
        req "imageBase64" => image_base64: &'a str,
    }
}
impl Invitation {
    pub fn receiver_unit_id(&self) -> String {
        format!("delivery-{}", &self.envelope.projection_id()[11..])
    }
    pub fn accept_body(&self, origin: &str) -> Result<Vec<u8>, Error> {
        self.validate_for(origin)?;
        // Accepted/expired invitations can still recover lost success responses; servers retain final signature/deadline/rule authority.
        let receiver_unit = self.receiver_unit_id();
        otter_core::json_vec_obj! {
            "envelope" => self.envelope,
            "expectedRevision" => self.revision,
            "expectedDigest" => self.digest,
            "receiverUnitId" => receiver_unit,
            "confirmed" => true,
        }
        .map_err(|_| Error::Json)
    }
}
impl Received {
    pub fn parse(
        bytes: &[u8],
        invitation: &Invitation,
        origin: &str,
        device: &str,
    ) -> Result<Self, Error> {
        if bytes.len() > MAX_RESPONSE {
            return Err(Error::Limit);
        }
        invitation.validate_for(origin)?;
        let wire: Wire<'_> = super::decode_enveloped(bytes)?;
        wire.envelope.validate(invitation.envelope.origin())?;
        if wire.envelope != invitation.envelope
            || !invitation.response_route(
                wire.route,
                wire.peer_id,
                wire.offline_transport,
                wire.delivery,
                device,
            )
            || !wire.linked
            || wire.receiver_device_id != device
            || !envelope::identifier(device)
            || wire.receiver_unit_id != invitation.receiver_unit_id()
            || !(invitation.revision..=envelope::MAX_REVISION).contains(&wire.revision)
            || !envelope::digest(&wire.digest)
        {
            return Err(Error::Response);
        }
        Self::from_wire(wire, invitation.offline.clone())
    }
    fn from_wire(wire: Wire<'_>, offline: Option<receive_route::Offline>) -> Result<Self, Error> {
        let snapshot = wire.snapshot.ok_or(Error::Snapshot)?;
        let editing = edit::parse(wire.editing, &wire.digest, wire.width, wire.height)?;
        if wire.envelope.snapshot_only()
            && (editing.is_some()
                || wire.revision != 1
                || wire.envelope.source_revision() != 1
                || wire.digest != wire.envelope.content_digest())
        {
            return Err(Error::Response);
        }
        if snapshot.width == 0
            || snapshot.height == 0
            || snapshot.width > 8192
            || snapshot.height > 8192
            || u64::from(snapshot.width) * u64::from(snapshot.height) > MAX_PIXELS
            || (wire.width, wire.height) != (snapshot.width, snapshot.height)
            || snapshot.image_base64.is_empty()
            || snapshot.image_base64.len() > MAX_PNG.div_ceil(3) * 4
        {
            return Err(Error::Snapshot);
        }
        // Budget covers decode destination capacity without retaining a second wire/Base64 string.
        let capacity = snapshot.image_base64.len().div_ceil(4) * 3;
        let mut lease = crate::pixels::reserve(capacity).ok_or(Error::Budget)?;
        let mut png = Vec::new();
        png.try_reserve_exact(capacity).map_err(|_| Error::Budget)?;
        if !lease.grow_to(png.capacity()) {
            return Err(Error::Budget);
        }
        STANDARD
            .decode_vec(snapshot.image_base64, &mut png)
            .map_err(|_| Error::Snapshot)?;
        if png.len() > MAX_PNG
            || !png.starts_with(b"\x89PNG\r\n\x1a\n")
            || format!("{:x}", Sha256::digest(&png)) != wire.digest
        {
            return Err(Error::Snapshot);
        }
        Ok(Self {
            envelope: wire.envelope,
            revision: wire.revision,
            digest: wire.digest,
            unit: wire.receiver_unit_id,
            device: wire.receiver_device_id,
            width: snapshot.width,
            height: snapshot.height,
            png: crate::pixels::Pixels::from_reserved(png, lease),
            offline,
            editing,
        })
    }
    /// The current thread must already initialize COM; only fully decoded, dimension-matched values enter session preparation.
    pub fn verify(self, stopped: impl Fn() -> bool) -> Result<Verified, Error> {
        if stopped() {
            return Err(Error::Stopped);
        }
        let image = crate::image_decode::Image::from_projection_png(
            &self.png,
            self.width,
            self.height,
            &stopped,
        )
        .map_err(|_| {
            if stopped() {
                Error::Stopped
            } else {
                Error::Snapshot
            }
        })?;
        if stopped() {
            return Err(Error::Stopped);
        }
        Ok(Verified {
            received: self,
            image,
            intent_id: None,
        })
    }
}
impl Verified {
    /// Only receiving workers bind once after original-request completion; old results cannot be reassigned to a new intent for the same delivery.
    pub fn bind_intent(mut self, ticket: &super::journal::Ticket) -> Result<Self, Error> {
        if self.device() != ticket.device()
            || self.unit() != ticket.unit()
            || self.envelope() != ticket.envelope()
            || self.received.offline != ticket.invitation().offline
            || self.revision() < ticket.invitation().revision()
            || self
                .intent_id
                .as_deref()
                .is_some_and(|id| id != ticket.intent_id())
        {
            return Err(Error::Response);
        }
        self.intent_id = Some(ticket.intent_id().into());
        Ok(self)
    }
    pub fn device(&self) -> &str {
        &self.received.device
    }
    pub fn envelope(&self) -> &Envelope {
        &self.received.envelope
    }
    pub fn revision(&self) -> u64 {
        self.received.revision
    }
    pub fn digest(&self) -> &str {
        &self.received.digest
    }
    pub fn unit(&self) -> &str {
        &self.received.unit
    }
    pub fn image(&self) -> &crate::image_decode::Image {
        &self.image
    }
    pub fn png(&self) -> &[u8] {
        &self.received.png
    }
    pub fn editing(&self) -> Option<&crate::projection_edit::Document> {
        self.received.editing.as_ref()
    }
}
impl std::fmt::Debug for Received {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReceivedProjection")
            .field("unit", &self.unit)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}
impl std::fmt::Debug for Verified {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.received.fmt(f)
    }
}
#[cfg(any(test, feature = "test-support"))]
#[path = "projection_receive_edit_tests.rs"]
pub mod edit_tests;
#[cfg(any(test, feature = "test-support"))]
#[path = "projection_accept_tests.rs"]
pub mod tests;

#[path = "projection_receive_read.rs"]
mod read;
pub use read::Read;
