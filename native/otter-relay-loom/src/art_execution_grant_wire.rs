//! Client wire DTOs for loom.art.local.grant.v1; Loom owns the protocol, without importing its private implementation.
use serde::Serialize;
pub const PROTOCOL: &str = "loom.art.local.grant.v1";
pub const SDK: &str = "otter.art.v1";
pub const DOMAIN: &[u8] = b"loom.art.local.grant.v1\0";
pub const MAX_ENVELOPE: usize = 24 * 1024;
pub const MAX_PAYLOAD: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub origin: String,
    pub request_id: String,
    pub device_id: String,
    pub workspace_id: String,
    pub instance_id: String,
    pub generation: u64,
    pub art_id: String,
    pub art_version: String,
    pub package_digest: String,
    pub sdk_version: String,
}
otter_core::impl_json_object! {
    for Binding (deny_unknown) {
        req "origin" => origin: String,
        req "requestId" => request_id: String,
        req "deviceId" => device_id: String,
        req "workspaceId" => workspace_id: String,
        req "instanceId" => instance_id: String,
        req "generation" => generation: u64,
        req "artId" => art_id: String,
        req "artVersion" => art_version: String,
        req "packageDigest" => package_digest: String,
        req "sdkVersion" => sdk_version: String,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    LocalState,
    Preview,
    LoomService,
    WorkspaceResult,
}
otter_core::impl_json_enum! {
    for Permission {
        "local_state" => LocalState,
        "preview" => Preview,
        "loom_service" => LoomService,
        "workspace_result" => WorkspaceResult,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub resource_id: String,
    pub digest: String,
    pub size: u64,
}
otter_core::impl_json_object! {
    for Source (deny_unknown) {
        req "resourceId" => resource_id: String,
        req "digest" => digest: String,
        req "size" => size: u64,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub protocol_version: String,
    pub grant_id: String,
    pub binding: Binding,
    pub execution_owner: String,
    pub result_owner: String,
    pub permissions: Vec<Permission>,
    pub services: Vec<String>,
    pub issued_at_ms: u64,
    pub expires_at_ms: u64,
    pub offline_until_ms: u64,
    pub source: Source,
}
otter_core::impl_json_object! {
    for Grant (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "grantId" => grant_id: String,
        req "binding" => binding: Binding,
        req "executionOwner" => execution_owner: String,
        req "resultOwner" => result_owner: String,
        req "permissions" => permissions: Vec<Permission>,
        req "services" => services: Vec<String>,
        req "issuedAtMs" => issued_at_ms: u64,
        req "expiresAtMs" => expires_at_ms: u64,
        req "offlineUntilMs" => offline_until_ms: u64,
        req "source" => source: Source,
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub algorithm: String,
    pub key_id: String,
    pub payload: String,
    pub signature: String,
}
otter_core::impl_json_object! {
    for Envelope (deny_unknown) {
        req "algorithm" => algorithm: String,
        req "keyId" => key_id: String,
        req "payload" => payload: String,
        req "signature" => signature: String,
    }
}
