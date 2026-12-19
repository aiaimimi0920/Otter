//! Independent client DTOs for Loom service replies; identities come from host requests, never fabricate authorization from replies.
use crate::art_execution_grant::wire::Binding;
use serde::Serialize;
use serde_json::Value;
pub(super) const PROTOCOL: &str = "loom.art.local.service.v1";
pub(super) const MAX_INPUT: usize = 64 * 1024;
pub(super) const MAX_REPLY: usize = 96 * 1024;
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub binding: Binding,
    pub grant_id: String,
    pub call_id: String,
    pub service: String,
}
otter_core::impl_json_object! {
    for Owner (deny_unknown) {
        req "binding" => binding: Binding,
        req "grantId" => grant_id: String,
        req "callId" => call_id: String,
        req "service" => service: String,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Accepted,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}
otter_core::impl_json_enum! {
    for Status {
        "accepted" => Accepted,
        "running" => Running,
        "succeeded" => Succeeded,
        "failed" => Failed,
        "cancelled" => Cancelled,
    }
}
impl Status {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Serialize))]
#[cfg_attr(test, serde(rename_all = "camelCase"))]
pub struct Reply {
    pub protocol_version: String,
    pub owner: Owner,
    pub sequence: u64,
    pub status: Status,
    #[cfg_attr(test, serde(skip_serializing_if = "Option::is_none"))]
    pub output: Option<Value>,
    pub error: Option<String>,
    pub progress: Option<Value>,
}
otter_core::impl_json_object! {
    for Reply (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "owner" => owner: Owner,
        req "sequence" => sequence: u64,
        req "status" => status: Status,
        def "output" => output: Option<Value> [seed otter_core::json_obj::SomeValue::<Value>::new()],
        def "error" => error: Option<String>,
        def "progress" => progress: Option<Value>,
    }
}
fn bounded(value: &Option<Value>, limit: usize) -> bool {
    value.as_ref().is_none_or(|v| {
        otter_core::json_utf8::JsonByteLimit::count(limit)
            .write_json(v)
            .is_ok()
    })
}
fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}
impl Reply {
    pub(super) fn parse(
        bytes: &[u8],
        owner: &Owner,
        prior: Option<&Self>,
    ) -> Result<Self, super::Error> {
        use super::Error;
        if bytes.len() > MAX_REPLY {
            return Err(Error::Limit);
        }
        let reply: Self = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Wire)?;
        if reply.protocol_version != PROTOCOL || &reply.owner != owner {
            return Err(Error::Identity);
        }
        if reply.sequence == 0 || reply.sequence > 9_007_199_254_740_991 {
            return Err(Error::Sequence);
        }
        let valid = match reply.status {
            Status::Succeeded => reply.output.is_some() && reply.error.is_none(),
            Status::Failed => {
                reply.output.is_none() && reply.error.as_deref().is_some_and(identifier)
            }
            _ => reply.output.is_none() && reply.error.is_none(),
        };
        if !valid {
            return Err(Error::Wire);
        }
        if !bounded(&reply.output, MAX_INPUT) || !bounded(&reply.progress, 4096) {
            return Err(Error::Limit);
        }
        if let Some(prior) = prior {
            if reply.sequence < prior.sequence
                || (reply.sequence == prior.sequence && &reply != prior)
                || (prior.status.terminal() && &reply != prior)
                || (prior.status == Status::Running && reply.status == Status::Accepted)
            {
                return Err(Error::Sequence);
            }
        }
        Ok(reply)
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "art_service_wire_tests.rs"]
mod tests;
