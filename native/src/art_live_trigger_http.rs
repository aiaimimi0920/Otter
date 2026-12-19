//! Exact local automatic-trigger operations over the original Device/nonce channel; never replay an unknown-outcome POST.
use super::*;
use crate::{
    art_live_trigger::{self as trigger, Reply, Scope},
    live_relay_trigger_registration::Condition,
};
use serde::Serialize;

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum TriggerOp<'a> {
    ScopeOnly {
        kind: &'static str,
        scope: &'a Scope,
    },
    Configure {
        kind: &'static str,
        configuration: ConfigureBody<'a>,
    },
    Ack {
        kind: &'static str,
        scope: &'a Scope,
        #[serde(rename = "deliveryId")]
        delivery_id: &'a str,
        receipt: &'a trigger::Receipt,
    },
}

#[derive(Serialize)]
pub(crate) struct ConfigureBody<'a> {
    pub scope: &'a Scope,
    pub consent: &'static str,
    pub condition: &'a Condition,
    pub sequence: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriggerBody<'a> {
    protocol_version: &'static str,
    binding: &'a crate::art_execution_grant::wire::Binding,
    grant: &'a crate::art_execution_grant::wire::Envelope,
    operation: TriggerOp<'a>,
}

impl LiveControl<'_> {
    pub(crate) fn local_art_trigger(
        &self,
        identity: &Identity,
        proof: &Proof,
        scope: &Scope,
        condition: &Condition,
        operation: TriggerOp<'_>,
        reducing: bool,
    ) -> Result<Reply, LiveError> {
        if !scope.validate()
            || condition.validate().is_err()
            || scope.session_id != identity.session()
            || scope.epoch != identity.epoch()
            || proof.binding.origin != self.client.origin()
            || proof.binding.device_id != self.session.device_id()
        {
            return Err(LiveError::Input);
        }
        if !reducing {
            proof.validate()?;
        }
        let body = otter_core::json_utf8::to_vec(&TriggerBody {
            protocol_version: trigger::PROTOCOL,
            binding: &proof.binding,
            grant: &proof.envelope,
            operation,
        })
        .map_err(|_| LiveError::Input)?;
        if body.len() > 32 * 1024 {
            return Err(LiveError::Input);
        }
        let bytes = self.send(
            "POST",
            "/v1/art/local/live-trigger",
            &body,
            Duration::from_secs(3),
        )?;
        if !reducing {
            proof.validate()?;
        }
        Reply::parse(
            &bytes,
            &proof.binding,
            proof.grant_id(),
            scope,
            condition,
            identity,
        )
    }
}
