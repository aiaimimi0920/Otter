//! Versioned pin policy snapshots are valid only for the reporting device and receiver.
use crate::loom_locale_protocol::{identifier, Receipt};
use otter_core::pin_interaction_policy::{
    PinDoubleClickAction, PinInteractionPolicy, MAX_REVISION,
};
use serde::Serialize;

pub const PROTOCOL: &str = "neuro.otter.pin-interaction.v2";
pub const MAX_JSON: usize = 8 * 1024;
pub const ENDPOINT: &str = "/v1/otter/pin-interaction-report";
pub const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub protocol: &'static str,
    pub receiver_id: String,
    pub receiver_generation: Option<String>,
    pub revision: u64,
    pub policy: PinInteractionPolicy,
    pub supported_double_click_actions: [PinDoubleClickAction; 5],
    pub result: Option<Receipt>,
}
#[derive(Debug)]
pub struct Request {
    pub request_id: String,
    pub expected_revision: u64,
    pub receiver_generation: String,
    pub expires_at: u64,
    pub valid_for_ms: u64,
    pub policy: PinInteractionPolicy,
}
otter_core::impl_json_object! {
    for Request (deny_unknown) {
        req "requestId" => request_id: String,
        req "expectedRevision" => expected_revision: u64,
        req "receiverGeneration" => receiver_generation: String,
        req "expiresAt" => expires_at: u64,
        req "validForMs" => valid_for_ms: u64,
        req "policy" => policy: PinInteractionPolicy,
    }
}
#[derive(Debug)]
pub struct Snapshot {
    protocol: String,
    loom_id: String,
    device_id: String,
    pub receiver_generation: String,
    pub request: Option<Request>,
}
otter_core::impl_json_object! {
    for Snapshot (deny_unknown) {
        req "protocol" => protocol: String,
        req "loomId" => loom_id: String,
        req "deviceId" => device_id: String,
        req "receiverGeneration" => receiver_generation: String,
        def "request" => request: Option<Request>,
    }
}

impl Snapshot {
    pub fn parse(
        bytes: &[u8],
        loom: &str,
        device: &str,
        generation: Option<&str>,
        now: u64,
    ) -> Result<Self, &'static str> {
        if bytes.len() > MAX_JSON {
            return Err("pin_interaction_response_limit");
        }
        let s: Self =
            crate::json_utf8::from_slice(bytes).map_err(|_| "pin_interaction_response_invalid")?;
        if s.protocol != PROTOCOL
            || s.loom_id != loom
            || s.device_id != device
            || s.receiver_generation.len() != 32
            || !s.receiver_generation.bytes().all(|c| c.is_ascii_hexdigit())
            || generation.is_some_and(|current| current != s.receiver_generation)
        {
            return Err("pin_interaction_response_identity");
        }
        if let Some(r) = &s.request {
            if generation.is_none()
                || !identifier(&r.request_id)
                || r.receiver_generation != s.receiver_generation
                || r.expected_revision >= MAX_REVISION
                || !(1..=15_000).contains(&r.valid_for_ms)
                || r.expires_at <= now
                || r.expires_at > now.saturating_add(15_000)
            {
                return Err("pin_interaction_request_invalid");
            }
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    const GEN: &str = "0123456789abcdef0123456789abcdef";
    #[test]
    fn loom_pin_interaction_protocol_rejects_foreign_stale_and_unbounded_input() {
        let valid = json!({"protocol":PROTOCOL,"loomId":"a","deviceId":"b","receiverGeneration":GEN,
            "request":{"requestId":"req","expectedRevision":0,"receiverGeneration":GEN,
                "expiresAt":12000,"validForMs":10000,"policy":{"doubleClickAction":"minify", "forceRedaction":true}}});
        let parse = |v: &Value, generation| {
            Snapshot::parse(&serde_json::to_vec(v).unwrap(), "a", "b", generation, 11000)
        };
        assert!(
            parse(&valid, Some(GEN))
                .unwrap()
                .request
                .unwrap()
                .policy
                .force_redaction
        );
        assert!(parse(&valid, None).is_err());
        let mut boot = valid.clone();
        boot["request"] = Value::Null;
        assert!(parse(&boot, None).is_ok());
        for (field, value) in [
            ("loomId", "elsewhere"),
            ("deviceId", "different"),
            ("receiverGeneration", "wrong"),
            ("protocol", "neuro.otter.shortcuts.v1"),
            ("protocol", "neuro.otter.pin-interaction.v1"),
        ] {
            let mut changed = valid.clone();
            changed[field] = value.into();
            assert!(parse(&changed, Some(GEN)).is_err(), "{field}");
        }
        for (field, value) in [
            ("receiverGeneration", json!("wrong")),
            ("expiresAt", json!(11000)),
            ("expiresAt", json!(26001)),
            ("validForMs", json!(0)),
            ("validForMs", json!(15001)),
            ("expectedRevision", json!(MAX_REVISION)),
            (
                "policy",
                json!({"doubleClickAction":"something-else","forceRedaction":true}),
            ),
            ("policy", json!({"doubleClickAction":"minify"})),
        ] {
            let mut changed = valid.clone();
            changed["request"][field] = value;
            assert!(parse(&changed, Some(GEN)).is_err(), "{field}");
        }
        assert!(Snapshot::parse(&vec![0; MAX_JSON + 1], "a", "b", Some(GEN), 11000).is_err());
    }
}
