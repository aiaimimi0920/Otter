//! Configuration-owned Art issuer trust document schema; pure JSON validation with no network or lease ownership.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub origin: String,
    pub key_id: String,
    pub public_key: String,
}
otter_core::impl_json_object! {
    for Entry (deny_unknown) {
        req "origin" => origin: String,
        req "keyId" => key_id: String,
        req "publicKey" => public_key: String,
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub issuers: Vec<Entry>,
}
otter_core::impl_json_object! {
    for Document (deny_unknown) {
        req "issuers" => issuers: Vec<Entry>,
    }
}
impl Document {
    pub fn validate(&self) -> Result<(), String> {
        if self.issuers.len() > 32 {
            return Err("Too many Art issuers".into());
        }
        let mut origins = std::collections::HashSet::new();
        for entry in &self.issuers {
            let canonical = crate::device_session_attempt::canonical_origin(&entry.origin)
                .map_err(|_| "Invalid Art issuer origin")?;
            if canonical != entry.origin || !origins.insert(&entry.origin) {
                return Err("Noncanonical or duplicate Art issuer origin".into());
            }
            if entry.key_id.is_empty()
                || entry.key_id.len() > 128
                || !entry
                    .key_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
            {
                return Err("Invalid Art issuer keyId".into());
            }
            if entry.public_key.len() != 44 {
                return Err("Invalid Art issuer key".into());
            }
            let bytes = STANDARD
                .decode(&entry.public_key)
                .map_err(|_| "Invalid Art issuer key")?;
            if bytes.len() != 32 || STANDARD.encode(&bytes) != entry.public_key {
                return Err("Invalid Art issuer key".into());
            }
        }
        Ok(())
    }
}
