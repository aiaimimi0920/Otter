//! Bounded receive write-ahead-intent format without tokens/images; local records are not new remote-accept authorization.
use super::*;
use crate::projection_delivery::{envelope, receive_route, Envelope, Invitation};
use serde::Serialize;

pub const MAX_ENTRIES: usize = 128;
pub const MAX_BYTES: usize = 512 * 1024;
#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    pub(super) intent_id: String,
    pub(super) envelope: Envelope,
    expected_revision: u64,
    expected_digest: String,
    pub(super) device: String,
    pub(super) unit: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) cleanup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) offline: Option<receive_route::Offline>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) public_invitation: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shared_origin: Option<String>,
}
otter_core::impl_json_object! {
    for Record (deny_unknown) {
        req "intentId" => intent_id: String,
        req "envelope" => envelope: Envelope,
        req "expectedRevision" => expected_revision: u64,
        req "expectedDigest" => expected_digest: String,
        req "device" => device: String,
        req "unit" => unit: String,
        def "cleanup" => cleanup: bool,
        def "offline" => offline: Option<receive_route::Offline> [with receive_route::some],
        def "publicInvitation" => public_invitation: bool,
        def "sharedOrigin" => shared_origin: Option<String> [with receive_route::some],
    }
}
#[derive(Serialize)]
pub(super) struct Document {
    version: u32,
    pub(super) entries: Vec<Record>,
}
otter_core::impl_json_object! {
    for Document (deny_unknown) {
        req "version" => version: u32,
        req "entries" => entries: Vec<Record>,
    }
}
impl Record {
    pub(super) fn new(invitation: &Invitation, device: &str) -> Result<Self, Error> {
        let guid =
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(|_| Error::Write)?;
        let value = Self {
            intent_id: format!("{guid:?}"),
            envelope: invitation.envelope().clone(),
            expected_revision: invitation.revision(),
            expected_digest: invitation.digest().into(),
            device: device.into(),
            unit: invitation.receiver_unit_id(),
            cleanup: false,
            offline: invitation.offline.clone(),
            public_invitation: invitation.public_invitation,
            shared_origin: invitation.shared_origin.clone(),
        };
        value.validate()?;
        Ok(value)
    }
    fn validate(&self) -> Result<(), Error> {
        self.envelope
            .validate(self.envelope.origin())
            .map_err(|_| Error::Format)?;
        if !intent_id(&self.intent_id)
            || (self.public_invitation && self.offline.is_some())
            || self.offline.as_ref().is_some_and(|route| !route.valid())
            || self.shared_origin.as_ref().is_some_and(|origin| {
                !self.public_invitation || envelope::canonical_origin(origin).as_ref() != Ok(origin)
            })
            || !envelope::identifier(&self.device)
            || self.unit != format!("delivery-{}", &self.envelope.projection_id()[11..])
            || !(self.envelope.source_revision()..=envelope::MAX_REVISION)
                .contains(&self.expected_revision)
            || !envelope::digest(&self.expected_digest)
        {
            return Err(Error::Format);
        }
        Ok(())
    }
    pub(super) fn same_key(&self, other: &Self) -> bool {
        self.envelope.origin() == other.envelope.origin()
            && self.envelope.projection_id() == other.envelope.projection_id()
    }
    pub(super) fn same_intent(&self, other: &Self) -> bool {
        self.intent_id == other.intent_id
            && self.envelope == other.envelope
            && self.expected_revision == other.expected_revision
            && self.expected_digest == other.expected_digest
            && self.device == other.device
            && self.unit == other.unit
            && self.offline == other.offline
            && self.public_invitation == other.public_invitation
            && self.shared_origin == other.shared_origin
    }
    pub(super) fn invitation(&self) -> Invitation {
        Invitation {
            envelope: self.envelope.clone(),
            revision: self.expected_revision,
            digest: self.expected_digest.clone(),
            source_name: self.envelope.source_device().into(),
            accepted: true,
            offline: self.offline.clone(),
            public_invitation: self.public_invitation,
            shared_origin: self.shared_origin.clone(),
        }
    }
}
pub(crate) fn intent_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, c)| {
            if [8, 13, 18, 23].contains(&index) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}
impl Document {
    pub(super) fn new(entries: Vec<Record>) -> Self {
        Self {
            version: 1,
            entries,
        }
    }
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Limit);
        }
        let value: Self =
            crate::projection_delivery::decode_enveloped(bytes).map_err(|_| Error::Format)?;
        if value.version != 1 || value.entries.len() > MAX_ENTRIES {
            return Err(Error::Format);
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut keys = std::collections::BTreeSet::new();
        for entry in &value.entries {
            entry.validate()?;
            if !ids.insert(&entry.intent_id)
                || !keys.insert((entry.envelope.origin(), entry.envelope.projection_id()))
            {
                return Err(Error::Format);
            }
        }
        Ok(value)
    }
}
