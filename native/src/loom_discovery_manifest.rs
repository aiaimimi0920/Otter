//! Bounded discovery-manifest parsing; return only validated bridge identity, without discovery-path trust or public credential serialization.
use crate::loom_bridge_identity::Identity;
use std::{collections::HashSet, net::IpAddr};
pub const MAX_BYTES: usize = 1024 * 1024;
#[derive(Debug, PartialEq)]
pub enum Error {
    TooLarge,
    Parse,
    Metadata,
    Transport,
    Capabilities,
    MissingBridge,
    Identity,
}

// Do not derive Debug/Serialize: raw manifests contain bridge tokens and HTTP bearer credentials.
struct Manifest {
    schema_version: u32,
    app_id: String,
    display_name: String,
    version: String,
    pid: Option<u32>,
    started_at: Option<serde_json::Value>,
    transport: Transport,
    capabilities: Vec<String>,
    hook_bridge: Option<Bridge>,
}
otter_core::impl_json_object! {
    for Manifest (allow_unknown) {
        req "schemaVersion" => schema_version: u32,
        req "appId" => app_id: String,
        req "displayName" => display_name: String,
        req "version" => version: String,
        def "pid" => pid: Option<u32>,
        def "startedAt" => started_at: Option<serde_json::Value>,
        req "transport" => transport: Transport,
        def "capabilities" => capabilities: Vec<String>,
        def "hookBridge" => hook_bridge: Option<Bridge>,
    }
}
struct Transport {
    kind: String,
    base_url: String,
    auth: Option<String>,
    auth_token: Option<String>,
}
otter_core::impl_json_object! {
    for Transport (allow_unknown) {
        req "type" => kind: String,
        req "baseUrl" => base_url: String,
        def "auth" => auth: Option<String>,
        def "authToken" => auth_token: Option<String>,
    }
}
struct Bridge {
    protocol: String,
    instance_id: String,
    endpoint: String,
    certificate_der_base64: String,
    certificate_sha256: String,
    auth_token: String,
}
otter_core::impl_json_object! {
    for Bridge (allow_unknown) {
        req "protocol" => protocol: String,
        req "instanceId" => instance_id: String,
        req "endpoint" => endpoint: String,
        req "certificateDerBase64" => certificate_der_base64: String,
        req "certificateSha256" => certificate_sha256: String,
        req "authToken" => auth_token: String,
    }
}

pub fn parse(bytes: &[u8]) -> Result<Identity, Error> {
    let manifest = validated(bytes)?;
    let bridge = manifest.hook_bridge.ok_or(Error::MissingBridge)?;
    Identity::validate(
        &bridge.protocol,
        &bridge.instance_id,
        &bridge.endpoint,
        &bridge.certificate_der_base64,
        &bridge.certificate_sha256,
        &bridge.auth_token,
    )
    .map_err(|_| Error::Identity)
}

/// HTTP media discovery does not require hookBridge; both paths share complete-manifest and transport validation.
pub fn parse_media(bytes: &[u8]) -> Result<crate::loom_media_target::Target, Error> {
    let manifest = validated(bytes)?;
    let transport = manifest.transport;
    let token = transport
        .auth
        .as_deref()
        .unwrap_or("none")
        .eq_ignore_ascii_case("bearer")
        .then(|| transport.auth_token.unwrap_or_default().trim().to_owned());
    Ok(crate::loom_media_target::Target::new(
        transport.base_url,
        token,
    ))
}

fn validated(bytes: &[u8]) -> Result<Manifest, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let manifest: Manifest = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Parse)?;
    if manifest.schema_version != 1
        || manifest.app_id != "loom"
        || manifest.display_name.trim().is_empty()
        || manifest.version.trim().is_empty()
        || manifest.pid.is_none()
        || manifest.started_at.is_none()
    {
        return Err(Error::Metadata);
    }
    validate_transport(&manifest.transport)?;
    let mut names = HashSet::new();
    for name in &manifest.capabilities {
        if name.trim().is_empty() || !names.insert(name.as_str()) {
            return Err(Error::Capabilities);
        }
    }
    if !["loom.runtime.probe.v1", "ai.chat.v1", "brain.plan"]
        .iter()
        .any(|required| names.contains(required))
    {
        return Err(Error::Capabilities);
    }
    Ok(manifest)
}

fn validate_transport(transport: &Transport) -> Result<(), Error> {
    if !transport.kind.eq_ignore_ascii_case("http") {
        return Err(Error::Transport);
    }
    let url = url::Url::parse(&transport.base_url).map_err(|_| Error::Transport)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Transport);
    }
    let host = url.host_str().ok_or(Error::Transport)?;
    let ip = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    let loopback = host.eq_ignore_ascii_case("localhost")
        || ip.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    // Match mainline default remote-surface manifest validation; bridge identity remains separately restricted to local IPv4 WSS.
    if url.scheme() == "http" && !loopback {
        return Err(Error::Transport);
    }
    let auth = transport.auth.as_deref().unwrap_or("none");
    if !auth.eq_ignore_ascii_case("none") && !auth.eq_ignore_ascii_case("bearer") {
        return Err(Error::Transport);
    }
    if auth.eq_ignore_ascii_case("bearer")
        && transport
            .auth_token
            .as_deref()
            .unwrap_or_default()
            .trim()
            .is_empty()
    {
        return Err(Error::Transport);
    }
    Ok(())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_discovery_manifest_tests.rs"]
mod tests;
