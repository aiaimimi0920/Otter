//! Deliver only complete successful results matching requests; effects remain reviewable data, not network-layer system/document operations.
use super::{catalog, Error};
use serde_json::Value;
#[derive(Debug, PartialEq, Eq)]
pub enum EffectKind {
    AttachmentUpsert,
    AttachmentRemove,
    NoticeShow,
    ClipboardWriteText,
    ExternalOpenUrl,
    OverlayInvalidate,
    ResourcePublish,
}
otter_core::impl_json_enum! {
    for EffectKind {
        "attachment.upsert" => AttachmentUpsert,
        "attachment.remove" => AttachmentRemove,
        "notice.show" => NoticeShow,
        "clipboard.writeText" => ClipboardWriteText,
        "external.openUrl" => ExternalOpenUrl,
        "overlay.invalidate" => OverlayInvalidate,
        "resource.publish" => ResourcePublish,
    }
}
#[derive(Debug)]
pub struct Effect {
    kind: EffectKind,
    payload: Value,
}
otter_core::impl_json_object! {
    for Effect (allow_unknown) {
        req "type" => kind: EffectKind,
        def "payload" => payload: Value,
    }
}
impl Effect {
    pub fn kind(&self) -> &EffectKind {
        &self.kind
    }
    pub fn payload(&self) -> &Value {
        &self.payload
    }
}
struct Wire {
    protocol: String,
    api_version: String,
    request_id: String,
    status: String,
    output: Value,
    effects: Vec<Effect>,
    error: Option<Remote>,
}
otter_core::impl_json_object! {
    for Wire (allow_unknown) {
        req "protocol" => protocol: String,
        req "apiVersion" => api_version: String,
        req "requestId" => request_id: String,
        req "status" => status: String,
        def "output" => output: Value,
        req "effects" => effects: Vec<Effect>,
        def "error" => error: Option<Remote>,
    }
}
struct Remote {
    code: String,
    message: String,
}
otter_core::impl_json_object! {
    for Remote (allow_unknown) {
        req "code" => code: String,
        req "message" => message: String,
    }
}
#[derive(Debug)]
pub struct Outcome {
    pub(super) plugin: String,
    pub(super) scope: String,
    pub(super) generation: u64,
    output: Value,
    effects: Vec<Effect>,
}
impl Outcome {
    pub fn plugin(&self) -> &str {
        &self.plugin
    }
    pub fn scope(&self) -> &str {
        &self.scope
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn output(&self) -> &Value {
        &self.output
    }
    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }
    #[cfg(test)]
    pub(super) fn parse(
        value: Value,
        expected: &str,
        plugin: String,
        scope: String,
        generation: u64,
    ) -> Result<Self, Error> {
        Self::parse_str(&value.to_string(), expected, plugin, scope, generation)
    }
    pub(super) fn parse_str(
        raw: &str,
        expected: &str,
        plugin: String,
        scope: String,
        generation: u64,
    ) -> Result<Self, Error> {
        let result: Wire = serde_json::from_str(raw).map_err(|_| Error::Wire)?;
        if result.protocol != catalog::PROTOCOL
            || result.api_version != catalog::API
            || result.request_id != expected
            || result.effects.len() > 256
        {
            return Err(Error::Wire);
        }
        if let Some(error) = &result.error {
            if !catalog::text(&error.code, 128) || !catalog::text(&error.message, 4096) {
                return Err(Error::Wire);
            }
        }
        match result.status.as_str() {
            "succeeded" => Ok(Self {
                plugin,
                scope,
                generation,
                output: result.output,
                effects: result.effects,
            }),
            "cancelled" => Err(Error::Cancelled),
            "failed" => match result.error {
                Some(error) => Err(Error::Remote {
                    code: error.code,
                    message: error.message,
                }),
                None => Err(Error::Denied),
            },
            // This RPC delivers complete results; accepted/progress cannot count as completion or authorize applying effects.
            _ => Err(Error::Wire),
        }
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_extension_result_tests.rs"]
mod tests;
