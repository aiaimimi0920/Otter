//! Production projection entry for local Loom: manifest authorization only registers locally; LAN always uses signed Device sessions.
use crate::{
    device_identity_store::Store, device_request_cancel::Cancel, device_session_attempt::Session,
    device_session_client::Client, loom_discovery,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{pki_types::CertificateDer, RootCertStore};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
use serde_json::json;
use serde_json::{Map, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
#[path = "loom_local_connection_http.rs"]
pub(crate) mod http;
#[path = "loom_local_connection_owner.rs"]
pub(crate) mod owner;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Discovery,
    LocalOnly,
    LocalHttp,
    LanDisabled,
    Response,
    DeviceDenied,
    AwaitingApproval,
    Store,
    Tls,
    Session(crate::device_session_client::Error),
    DisconnectConfig(crate::device_authorization_config::Error),
    DisconnectExchange(crate::device_session_client::Error),
    Stopped,
    Worker,
}
pub(crate) struct Connected {
    pub origin: String,
    pub session: Session,
    pub roots: RootCertStore,
    pub profile: PathBuf,
    pub name: String,
    pub loom_id: String,
}
type TrustEntry = (PathBuf, String, RootCertStore);
static TRUST: OnceLock<Mutex<Vec<TrustEntry>>> = OnceLock::new();
pub(crate) fn roots(profile: &Path, origin: &str) -> Option<RootCertStore> {
    TRUST
        .get()?
        .lock()
        .ok()?
        .iter()
        .find(|(p, o, _)| p == profile && o == origin)
        .map(|(_, _, r)| r.clone())
}
pub(crate) fn remember(connected: &Connected) -> Result<(), Error> {
    let mut entries = TRUST
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map_err(|_| Error::Tls)?;
    if let Some(entry) = entries.iter_mut().find(|(p, _, _)| p == &connected.profile) {
        entry.1 = connected.origin.clone();
        entry.2 = connected.roots.clone();
    } else {
        if entries.len() >= 8 {
            return Err(Error::Tls);
        }
        entries.push((
            connected.profile.clone(),
            connected.origin.clone(),
            connected.roots.clone(),
        ));
    }
    Ok(())
}
struct Device {
    id: String,
    public_key: Option<String>,
    approval: String,
    enabled: bool,
}
otter_core::impl_json_object! {
    for Device (allow_unknown) {
        req "id" => id: String,
        def "publicKey" => public_key: Option<String>,
        req "approval" => approval: String,
        req "enabled" => enabled: bool,
    }
}
struct Registry {
    devices: Vec<Device>,
    pending: Vec<Device>,
}
otter_core::impl_json_object! {
    for Registry (allow_unknown) {
        req "devices" => devices: Vec<Device>,
        req "pending" => pending: Vec<Device>,
    }
}
fn own_device(registry: Registry, public: &str) -> Result<Option<Device>, Error> {
    let mut devices = registry
        .devices
        .into_iter()
        .chain(registry.pending)
        .filter(|d| d.public_key.as_deref() == Some(public));
    let Some(device) = devices.next() else {
        return Ok(None);
    };
    if devices.next().is_some()
        || !device.enabled
        || !matches!(device.approval.as_str(), "pending" | "approved")
        || device.id.is_empty()
        || device.id.len() > 160
        || !device
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        return Err(Error::DeviceDenied);
    }
    Ok(Some(device))
}
pub(crate) fn connect(
    discovery: loom_discovery::Config,
    profile: &Path,
    cancel: &Cancel,
) -> Result<Connected, Error> {
    if let Some(remote) = crate::loom_remote_connection::Document::load(profile)? {
        if let Some(result) = connect_selected_local(
            discovery,
            &remote.origin,
            Some(&remote.loom_id),
            profile,
            cancel,
        ) {
            return result;
        }
        return remote.connect(profile, cancel);
    }
    connect_local(discovery, profile, cancel)
}
fn connect_local(
    discovery: loom_discovery::Config,
    profile: &Path,
    cancel: &Cancel,
) -> Result<Connected, Error> {
    let local = http::Local::new(discovery.load_media().map_err(|_| Error::Discovery)?)?;
    let info = local.request("/v1/otter/identity", None, cancel)?;
    connect_discovered_local(local, info, profile, cancel, false)
}
fn connect_discovered_local(
    local: http::Local,
    info: Value,
    profile: &Path,
    cancel: &Cancel,
    require_existing_approval: bool,
) -> Result<Connected, Error> {
    if info["protocolVersion"] != "loom.connection.v1" || info["discoverable"] != true {
        return Err(Error::LanDisabled);
    }
    let loom_id = info["loomId"]
        .as_str()
        .filter(|id| crate::projection_delivery::share::loom_id(id))
        .ok_or(Error::Response)?;
    let origin = info["endpoint"].as_str().ok_or(Error::Response)?;
    let origin =
        crate::device_session_attempt::canonical_origin(origin).map_err(|_| Error::Response)?;
    let certificate = info["certificate"]
        .as_str()
        .filter(|s| s.len() <= 8192)
        .ok_or(Error::Response)?;
    let certificate = STANDARD.decode(certificate).map_err(|_| Error::Tls)?;
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(certificate))
        .map_err(|_| Error::Tls)?;
    let url = url::Url::parse(&origin).map_err(|_| Error::Response)?;
    let host = url
        .host_str()
        .ok_or(Error::Response)?
        .trim_matches(['[', ']']);
    let addresses = crate::loom_address_resolver::resolve(
        host,
        url.port_or_known_default().ok_or(Error::Response)?,
        cancel,
    )
    .map_err(|_| Error::Tls)?;
    let client = Client::new(&origin, roots.clone(), addresses).map_err(|_| Error::Tls)?;
    // Read actual TLS identity before registration; manifest/broadcast claims never count as successful handshakes.
    let (status, bytes) = client
        .exchange(
            crate::device_session_client::Request {
                method: "GET",
                path: "/v1/otter/identity",
                body: &[],
                device: None,
                limit: 16 * 1024,
            },
            cancel.flag(),
            &mut |handle| cancel.install(handle),
            std::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .map_err(|_| Error::Tls)?;
    cancel.clear();
    let remote: Value = crate::json_utf8::from_slice(&bytes).map_err(|_| Error::Response)?;
    if status != 200
        || remote["protocolVersion"] != "loom.connection.v1"
        || remote["loomId"] != loom_id
        || remote["endpoint"] != origin
    {
        return Err(Error::Tls);
    }
    let store = Store::new(profile).map_err(|_| Error::Store)?;
    let mut loaded = if require_existing_approval {
        store.load_existing().map_err(|error| match error {
            crate::device_identity_store::Error::Missing => Error::DeviceDenied,
            _ => Error::Store,
        })?
    } else {
        store.load_or_create().map_err(|_| Error::Store)?
    };
    let public = loaded.identity().public_key().map_err(|_| Error::Store)?;
    let registry = local.request_typed("/v1/devices", None, cancel)?;
    let device = match own_device(registry, &public)? {
        Some(device) if device.approval == "approved" => device,
        // A saved endpoint may now belong to another Loom installation. Only
        // independently approved local pairing permits automatic recovery here.
        _ if require_existing_approval => return Err(Error::DeviceDenied),
        Some(device) => {
            let registry = local.request_typed(
                &format!("/v1/devices/{}/approve", device.id),
                Some(Value::Object(Map::new())),
                cancel,
            )?;
            own_device(registry, &public)?.ok_or(Error::Response)?
        }
        None => {
            let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Otter".into());
            let registry = local.request_typed(
                "/v1/devices",
                Some(otter_core::json_obj_lit! {
                    "name" => name,
                    "kind" => "computer",
                    "address" => "otter://local",
                    "publicKey" => public.as_str(),
                }),
                cancel,
            )?;
            own_device(registry, &public)?.ok_or(Error::Response)?
        }
    };
    if device.approval != "approved" {
        return Err(Error::DeviceDenied);
    }
    if loaded.identity().device_id() != Some(device.id.as_str()) {
        store
            .bind_and_save(&mut loaded, &device.id)
            .map_err(|_| Error::Store)?;
    }
    let session = client
        .issue_once(loaded.identity(), cancel.flag(), |handle| {
            cancel.install(handle)
        })
        .map_err(Error::Session)?;
    cancel.clear();
    if cancel.is_stopped() {
        return Err(Error::Stopped);
    }
    let name = crate::live_relay_http::Control::new(&client, &session, cancel)
        .loom_account(loom_id)
        .map_err(|_| Error::Response)?;
    Ok(Connected {
        origin,
        session,
        roots,
        profile: profile.into(),
        name: name.unwrap_or_else(|| "未登录账号".into()),
        loom_id: loom_id.into(),
    })
}
pub(crate) fn connect_selected_local(
    discovery: loom_discovery::Config,
    origin: &str,
    previous_loom: Option<&str>,
    profile: &Path,
    cancel: &Cancel,
) -> Option<Result<Connected, Error>> {
    let local = http::Local::new(discovery.load_media().ok()?).ok()?;
    let info = local.request("/v1/otter/identity", None, cancel).ok()?;
    (info["endpoint"] == origin).then(|| {
        let require_existing = previous_loom.is_some_and(|id| info["loomId"] != id);
        connect_discovered_local(local, info, profile, cancel, require_existing)
    })
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_local_connection_tests.rs"]
mod tests;
