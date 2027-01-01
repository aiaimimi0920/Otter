//! Strict wire format for local automatic triggers; JS receives no host authorization, and only Loom evaluates conditions.
use crate::{
    art_execution_grant::wire::Binding, live_relay_trigger_registration::Condition,
    live_relay_viewer_identity::Identity,
};
pub use otter_surface_engine::surface_live_trigger_event::{
    identifier, Delivery, Event, MAX_DELIVERY, MAX_SEQUENCE,
};
use serde::{Deserialize, Serialize};
pub const PROTOCOL: &str = "loom.art.local.live-trigger.v1";
#[path = "art_live_trigger_queue.rs"]
pub mod queue;
#[path = "art_live_trigger_ticket.rs"]
pub mod ticket;
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub session_id: String,
    pub epoch: u64,
    pub binding_id: String,
    pub authorization_id: String,
}
otter_core::impl_json_object! {
    for Scope (deny_unknown) {
        req "sessionId" => session_id: String,
        req "epoch" => epoch: u64,
        req "bindingId" => binding_id: String,
        req "authorizationId" => authorization_id: String,
    }
}
impl Scope {
    pub fn validate(&self) -> bool {
        [&self.session_id, &self.binding_id, &self.authorization_id]
            .into_iter()
            .all(|v| identifier(v))
            && self.binding_id.starts_with("local-art:")
            && (1..=MAX_SEQUENCE).contains(&self.epoch)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Receipt {
    Applied { formal_revision: u64 },
    NoResult,
    Failed,
    Cancelled,
}
impl<'de> Deserialize<'de> for Receipt {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReceiptVisitor;
        impl<'de> serde::de::Visitor<'de> for ReceiptVisitor {
            type Value = Receipt;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                otter_core::json_obj::expect_object(f)
            }
            #[inline(never)]
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use otter_core::json_obj as jo;
                const ALL: &[&str] = &["kind", "formalRevision"];
                fn lookup(k: &str) -> Option<usize> {
                    match k {
                        "kind" => Some(0),
                        "formalRevision" => Some(1),
                        _ => None,
                    }
                }
                let mut kind: Option<String> = None;
                let mut rev: Option<u64> = None;
                let mut seen = 0u64;
                while let Some(idx) = jo::next_key_idx(&mut map, lookup, Some(ALL))? {
                    match idx {
                        0 => jo::set_field(&mut map, &mut kind, &mut seen, 0, "kind")?,
                        1 => jo::set_field(&mut map, &mut rev, &mut seen, 1, "formalRevision")?,
                        _ => unreachable!(),
                    }
                }
                match kind.as_deref() {
                    Some("applied") => {
                        jo::check_variant_mask(seen, 0b11, 0b11, ALL, ALL)?;
                        rev.map(|formal_revision| Receipt::Applied { formal_revision })
                            .ok_or_else(|| jo::miss(""))
                    }
                    Some("no_result") => {
                        jo::check_variant_mask(seen, 0b01, 0b01, ALL, &["kind"])?;
                        Ok(Receipt::NoResult)
                    }
                    Some("failed") => {
                        jo::check_variant_mask(seen, 0b01, 0b01, ALL, &["kind"])?;
                        Ok(Receipt::Failed)
                    }
                    Some("cancelled") => {
                        jo::check_variant_mask(seen, 0b01, 0b01, ALL, &["kind"])?;
                        Ok(Receipt::Cancelled)
                    }
                    Some(other) => Err(jo::unknown_variant(
                        other,
                        &["applied", "no_result", "failed", "cancelled"],
                    )),
                    None => Err(jo::miss("kind")),
                }
            }
        }
        deserializer.deserialize_map(ReceiptVisitor)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Ready,
    Claimed,
    Acknowledged,
    Expired,
    Stopped,
}
otter_core::impl_json_enum! {
    for Status {
        "idle" => Idle,
        "ready" => Ready,
        "claimed" => Claimed,
        "acknowledged" => Acknowledged,
        "expired" => Expired,
        "stopped" => Stopped,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    UserStopped,
    GrantExpired,
    ClockRegressed,
    DeliveryExpired,
    ViewerDisconnected,
    ApprovalChanged,
    DeliveryLimit,
}
otter_core::impl_json_enum! {
    for StopReason {
        "user_stopped" => UserStopped,
        "grant_expired" => GrantExpired,
        "clock_regressed" => ClockRegressed,
        "delivery_expired" => DeliveryExpired,
        "viewer_disconnected" => ViewerDisconnected,
        "approval_changed" => ApprovalChanged,
        "delivery_limit" => DeliveryLimit,
    }
}
pub struct Reply {
    pub protocol_version: String,
    pub binding: Binding,
    pub grant_id: String,
    pub scope: Scope,
    pub condition: Condition,
    pub enabled: bool,
    pub status: Status,
    pub reason: Option<StopReason>,
    pub delivery_id: Option<String>,
    pub receipt: Option<Receipt>,
    pub delivery: Option<Delivery>,
}
otter_core::impl_json_object! {
    for Reply (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "binding" => binding: Binding,
        req "grantId" => grant_id: String,
        req "scope" => scope: Scope,
        req "condition" => condition: Condition,
        req "enabled" => enabled: bool,
        req "status" => status: Status,
        def "reason" => reason: Option<StopReason>,
        def "deliveryId" => delivery_id: Option<String>,
        def "receipt" => receipt: Option<Receipt>,
        def "delivery" => delivery: Option<Delivery>,
    }
}
impl Reply {
    pub fn confirms_ack(&self, delivery_id: &str, receipt: &Receipt) -> bool {
        self.status == Status::Acknowledged
            && self.delivery_id.as_deref() == Some(delivery_id)
            && self.receipt.as_ref() == Some(receipt)
            && self.delivery.is_none()
    }

    pub fn parse(
        bytes: &[u8],
        binding: &Binding,
        grant: &str,
        scope: &Scope,
        condition: &Condition,
        identity: &Identity,
    ) -> Result<Self, crate::live_relay_http::Error> {
        use crate::live_relay_http::Error;
        if bytes.is_empty() || bytes.len() > 32 * 1024 {
            return Err(Error::Input);
        }
        let r: Self = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Input)?;
        if r.protocol_version != PROTOCOL
            || &r.binding != binding
            || r.grant_id != grant
            || &r.scope != scope
            || !r.scope.validate()
            || &r.condition != condition
            || r.condition.validate().is_err()
            || r.condition.revision > MAX_SEQUENCE
            || r.scope.session_id != identity.session()
            || r.scope.epoch != identity.epoch()
            || r.delivery_id.as_ref().is_some_and(|id| !identifier(id))
        {
            return Err(Error::Input);
        }
        let valid = match r.status {
            Status::Idle => {
                r.enabled && r.reason.is_none() && r.delivery_id.is_none() && r.receipt.is_none()
            }
            Status::Ready | Status::Claimed => {
                r.enabled && r.reason.is_none() && r.delivery_id.is_some() && r.receipt.is_none()
            }
            Status::Acknowledged => {
                r.enabled && r.reason.is_none() && r.delivery_id.is_some() && r.receipt.is_some()
            }
            Status::Expired | Status::Stopped => !r.enabled && r.reason.is_some(),
        };
        if !valid
            || matches!(r.receipt, Some(Receipt::Applied { formal_revision }) if !(1..=MAX_SEQUENCE).contains(&formal_revision))
            || r.delivery.as_ref().is_some_and(|d| {
                r.status != Status::Claimed
                    || !d.validate()
                    || Some(&d.delivery_id) != r.delivery_id.as_ref()
                    || d.condition_revision != condition.revision
                    || d.observation.observation_id != condition.observation_id
                    || d.source_device_id != identity.source_device()
            })
        {
            return Err(Error::Input);
        }
        Ok(r)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "art_live_trigger_tests.rs"]
pub mod tests;
