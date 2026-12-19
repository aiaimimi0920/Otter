//! Bounded shape/origin checks for traditional signed invitations; authenticated Loom still verifies signatures, without invented local authorization.
use super::Error;
use serde::{Deserialize, Serialize};
#[path = "projection_sender_signing.rs"]
mod signing;

pub(super) const MAX_REVISION: u64 = 9_007_199_254_740_991;
#[derive(Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Content {
    pub kind: String,
    pub digest: String,
}
otter_core::impl_json_object! {
    for Content (deny_unknown) {
        req "kind" => kind: String,
        req "digest" => digest: String,
    }
}
#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Signature {
    pub algorithm: String,
    pub key_id: String,
    pub value: String,
}
otter_core::impl_json_object! {
    for Signature (deny_unknown) {
        req "algorithm" => algorithm: String,
        req "keyId" => key_id: String,
        req "value" => value: String,
    }
}
pub(crate) struct RawWireSource {
    pub device_id: String,
    pub account_id: Option<String>,
    pub public_key: Option<String>,
    pub session_id: String,
    pub unit_id: String,
    pub revision: u64,
}
otter_core::impl_json_object! {
    for RawWireSource (deny_unknown) {
        req "deviceId" => device_id: String,
        def "accountId" => account_id: Option<String> [seed otter_core::json_obj::SomeValue::<String>::new()],
        def "publicKey" => public_key: Option<String> [seed otter_core::json_obj::SomeValue::<String>::new()],
        req "sessionId" => session_id: String,
        req "unitId" => unit_id: String,
        req "revision" => revision: u64,
    }
}
pub(crate) struct RawWireEnvelope {
    pub protocol: String,
    pub projection_id: String,
    pub server_origin: String,
    pub source: RawWireSource,
    pub content: Content,
    pub expires_at_ms: u64,
    pub nonce: String,
    pub signature: Signature,
}
otter_core::impl_json_object! {
    for RawWireEnvelope (deny_unknown) {
        req "protocol" => protocol: String,
        req "projectionId" => projection_id: String,
        req "serverOrigin" => server_origin: String,
        req "source" => source: RawWireSource,
        req "content" => content: Content,
        req "expiresAtMs" => expires_at_ms: u64,
        req "nonce" => nonce: String,
        req "signature" => signature: Signature,
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawWireSourceRef<'a> {
    pub device_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_key: Option<&'a str>,
    pub session_id: &'a str,
    pub unit_id: &'a str,
    pub revision: u64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawWireEnvelopeRef<'a> {
    pub protocol: &'a str,
    pub projection_id: &'a str,
    pub server_origin: &'a str,
    pub source: RawWireSourceRef<'a>,
    pub content: &'a Content,
    pub expires_at_ms: u64,
    pub nonce: &'a str,
    pub signature: &'a Signature,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Envelope {
    protocol: String,
    projection_id: String,
    server_origin: String,
    source: Source,
    content: Content,
    expires_at_ms: u64,
    nonce: String,
    signature: Signature,
}
#[derive(Clone, PartialEq, Eq)]
struct Source {
    device_id: String,
    session_id: String,
    unit_id: String,
    revision: u64,
}
impl Serialize for Envelope {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawWireEnvelopeRef {
            protocol: &self.protocol,
            projection_id: &self.projection_id,
            server_origin: &self.server_origin,
            source: RawWireSourceRef {
                device_id: &self.source.device_id,
                account_id: None,
                public_key: None,
                session_id: &self.source.session_id,
                unit_id: &self.source.unit_id,
                revision: self.source.revision,
            },
            content: &self.content,
            expires_at_ms: self.expires_at_ms,
            nonce: &self.nonce,
            signature: &self.signature,
        }
        .serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        let raw = RawWireEnvelope::deserialize(deserializer)?;
        if raw.source.account_id.is_some() {
            return Err(D::Error::unknown_field(
                "accountId",
                &["deviceId", "sessionId", "unitId", "revision"],
            ));
        }
        if raw.source.public_key.is_some() {
            return Err(D::Error::unknown_field(
                "publicKey",
                &["deviceId", "sessionId", "unitId", "revision"],
            ));
        }
        Ok(Self {
            protocol: raw.protocol,
            projection_id: raw.projection_id,
            server_origin: raw.server_origin,
            source: Source {
                device_id: raw.source.device_id,
                session_id: raw.source.session_id,
                unit_id: raw.source.unit_id,
                revision: raw.source.revision,
            },
            content: raw.content,
            expires_at_ms: raw.expires_at_ms,
            nonce: raw.nonce,
            signature: raw.signature,
        })
    }
}
impl std::fmt::Debug for Envelope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Invitations may become later receive credentials; Debug omits signatures, nonces, and full wire data.
        f.debug_struct("ProjectionEnvelope")
            .field("projection_id", &self.projection_id)
            .finish_non_exhaustive()
    }
}
impl Envelope {
    pub fn projection_id(&self) -> &str {
        &self.projection_id
    }
    pub fn origin(&self) -> &str {
        &self.server_origin
    }
    pub fn source_device(&self) -> &str {
        &self.source.device_id
    }
    pub fn source_revision(&self) -> u64 {
        self.source.revision
    }
    pub(crate) fn source_session(&self) -> &str {
        &self.source.session_id
    }
    pub(crate) fn snapshot_only(&self) -> bool {
        self.source
            .session_id
            .starts_with("session:otter-snapshot:")
    }
    pub fn expires_at_ms(&self) -> u64 {
        self.expires_at_ms
    }
    pub(super) fn validate(&self, origin: &str) -> Result<(), Error> {
        if self.protocol != "neuro.qr-projection.v1"
            || !self
                .projection_id
                .strip_prefix("projection:")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()))
            || canonical_origin(&self.server_origin).as_deref() != Ok(self.server_origin.as_str())
            || !identifier(&self.source.device_id)
            || !identifier(&self.source.session_id)
            || !identifier(&self.source.unit_id)
            || !(1..=MAX_REVISION).contains(&self.source.revision)
            || !matches!(self.content.kind.as_str(), "sticker" | "art")
            || !digest(&self.content.digest)
            || self.nonce.len() != 32
            || !self.nonce.bytes().all(|c| c.is_ascii_hexdigit())
            || !(1..=MAX_REVISION).contains(&self.expires_at_ms)
            || self.signature.algorithm != "ed25519"
            || self.signature.key_id != self.source.device_id
            || self.signature.value.len() != 86
            || !self
                .signature
                .value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        {
            return Err(Error::Envelope);
        }
        if self.server_origin != origin {
            return Err(Error::Origin);
        }
        Ok(())
    }
}
pub(super) fn canonical_origin(value: &str) -> Result<String, Error> {
    if value.len() > 256 || !value.is_ascii() || value.contains('\\') {
        return Err(Error::Origin);
    }
    crate::device_session_attempt::canonical_origin(value).map_err(|_| Error::Origin)
}
pub(super) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._:/-".contains(&c))
}
pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
