//! Pure credential-free Live trigger event payload passed to QuickJS children.
use crate::live_relay_observation::Observation;
use serde::{Deserialize, Serialize};

pub const MAX_DELIVERY: usize = 16 * 1024;
pub const MAX_SEQUENCE: u64 = crate::live_input::MAX_SEQUENCE;

pub fn identifier(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 160
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/".contains(&b))
}

fn deserialize_observation<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Observation, D::Error> {
    let raw = <&'de serde_json::value::RawValue>::deserialize(deserializer)?;
    Observation::from_json_str(raw.get()).map_err(serde::de::Error::custom)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub delivery_id: String,
    pub callback: String,
    pub condition_revision: u64,
    pub observation: Observation,
    pub source_device_id: String,
    pub expires_at_ms: u64,
}
otter_core::impl_json_object! {
    for Delivery (deny_unknown) {
        req "deliveryId" => delivery_id: String,
        req "callback" => callback: String,
        req "conditionRevision" => condition_revision: u64,
        req "observation" => observation: Observation [with deserialize_observation],
        req "sourceDeviceId" => source_device_id: String,
        req "expiresAtMs" => expires_at_ms: u64,
    }
}
impl Delivery {
    pub fn validate(&self) -> bool {
        identifier(&self.delivery_id)
            && identifier(&self.source_device_id)
            && self.callback == "onLiveTrigger"
            && (1..=MAX_SEQUENCE).contains(&self.condition_revision)
            && (1..=MAX_SEQUENCE).contains(&self.observation.sequence)
            && self.expires_at_ms <= MAX_SEQUENCE
            && self.expires_at_ms > self.observation.observed_at_ms
            && self.expires_at_ms <= self.observation.observed_at_ms.saturating_add(30_000)
            && self.observation.validate().is_ok()
            && otter_core::json_utf8::to_vec(self).is_ok_and(|b| b.len() <= MAX_DELIVERY)
    }
}

/// Send the child only credential-free events, without signed grants or writable host identity.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub session_id: String,
    pub epoch: u64,
    pub delivery: Delivery,
}
otter_core::impl_json_object! {
    for Event (deny_unknown) {
        req "sessionId" => session_id: String,
        req "epoch" => epoch: u64,
        req "delivery" => delivery: Delivery,
    }
}
impl Event {
    pub fn validate(&self) -> bool {
        identifier(&self.session_id)
            && (1..=MAX_SEQUENCE).contains(&self.epoch)
            && self.delivery.validate()
    }
}
