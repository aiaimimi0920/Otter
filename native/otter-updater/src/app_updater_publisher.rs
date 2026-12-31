//! Bind archive observations and the extracted EXE/DLL to the local Otter publisher policy.
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{UnparsedPublicKey, ED25519};
use std::{
    collections::HashMap, io::Read, process::Child, sync::atomic::AtomicBool, time::Duration,
};

const BAD: &str = "Invalid Otter package";
const UNTRUSTED: &str = "Otter publisher verification failed";
const SCHEMA: &str = "neuro-application-signature-v1";
// 65 names (512 bytes), sizes, hashes, two 64 KiB JSON files and a 2 KiB signature, Base64-framed.
const MAX_REPORT: usize = 256 * 1024;

pub(super) struct Policy<'a> {
    pub resource: &'a str,
    pub version: &'a str,
    pub key: Option<&'a [u8; 32]>,
}

pub(super) fn decode_key(raw: &str) -> Result<[u8; 32], &'static str> {
    if raw.len() != 44 {
        return Err(UNTRUSTED);
    }
    let key: [u8; 32] = STANDARD
        .decode(raw)
        .map_err(|_| UNTRUSTED)?
        .try_into()
        .map_err(|_| UNTRUSTED)?;
    if key == [0; 32] {
        return Err(UNTRUSTED);
    }
    Ok(key)
}

// Drain while waiting: even a valid manifest can exceed the Windows pipe buffer.
// wait_child kills and reaps on cancellation/timeout; always join the bounded reader.
pub(super) fn read_report(child: &mut Child, alive: &AtomicBool) -> Result<String, String> {
    let pipe = child.stdout.take().ok_or(BAD)?;
    let reader = std::thread::Builder::new()
        .spawn(move || {
            let mut report = String::new();
            pipe.take(MAX_REPORT as u64 + 1)
                .read_to_string(&mut report)?;
            Ok::<_, std::io::Error>(report)
        })
        .map_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
            "Cannot read update metadata"
        })?;
    let status = super::stage::wait_child(child, alive, Duration::from_secs(60));
    let report = reader.join();
    status?;
    let report = report.map_err(|_| BAD)?.map_err(|_| BAD)?;
    if report.len() > MAX_REPORT {
        return Err(BAD.into());
    }
    Ok(report)
}

struct Manifest {
    schema: String,
    kind: String,
    files: Vec<Entry>,
}
otter_core::impl_json_object! {
    for Manifest (deny_unknown) {
        req "schema" => schema: String,
        req "kind" => kind: String,
        req "files" => files: Vec<Entry>,
    }
}
struct Entry {
    path: String,
    size: u64,
    sha256: String,
}
otter_core::impl_json_object! {
    for Entry (deny_unknown) {
        req "path" => path: String,
        req "size" => size: u64,
        req "sha256" => sha256: String,
    }
}
struct Application {
    schema: u32,
    version: String,
    platform: String,
    entry: String,
}
otter_core::impl_json_object! {
    for Application (deny_unknown) {
        req "schemaVersion" => schema: u32,
        req "version" => version: String,
        req "platform" => platform: String,
        req "entry" => entry: String,
    }
}
struct Publisher {
    schema: String,
    product: String,
    resource: String,
    key: String,
    signature: String,
}
otter_core::impl_json_object! {
    for Publisher (deny_unknown) {
        req "schema" => schema: String,
        req "product" => product: String,
        req "resourceId" => resource: String,
        req "publicKey" => key: String,
        req "signature" => signature: String,
    }
}

struct Observation<'a> {
    size: u64,
    digest: &'a str,
    body: Vec<u8>,
}

fn observations(lines: &str) -> Result<HashMap<String, Observation<'_>>, &'static str> {
    let mut files = HashMap::new();
    for line in lines.lines() {
        let mut fields = line.split(':');
        let name = STANDARD
            .decode(fields.next().ok_or(BAD)?)
            .map_err(|_| BAD)?;
        let path = String::from_utf8(name).map_err(|_| BAD)?;
        let size = fields.next().ok_or(BAD)?.parse().map_err(|_| BAD)?;
        let digest = fields.next().ok_or(BAD)?;
        let body = STANDARD
            .decode(fields.next().ok_or(BAD)?)
            .map_err(|_| BAD)?;
        if fields.next().is_some()
            || files.len() >= 65
            || path.is_empty()
            || path.len() > 512
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(BAD);
        }
        let limit = match path.as_str() {
            "manifest.json" | "application.json" => 65536,
            "publisher.json" => 2048,
            _ => 0,
        };
        if body.len() > limit
            || (limit > 0
                && (body.len() as u64 != size || super::verify_sha256(&body, digest).is_err()))
        {
            return Err(BAD);
        }
        if files
            .insert(path, Observation { size, digest, body })
            .is_some()
        {
            return Err(BAD);
        }
    }
    Ok(files)
}

pub(super) fn verify(report: &str, policy: Option<Policy<'_>>) -> Result<(String, String), String> {
    let (lines, hashes) = report.rsplit_once('\n').unwrap_or(("", report));
    if hashes.len() != 128 || !hashes.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BAD.into());
    }
    let (exe, dll) = hashes.split_at(64);
    if let Some(policy) = policy {
        verify_catalog(lines, &policy, exe, dll)?;
    } else if report != hashes {
        return Err(BAD.into());
    }
    Ok((exe.into(), dll.into()))
}

fn verify_catalog(
    lines: &str,
    policy: &Policy<'_>,
    exe: &str,
    dll: &str,
) -> Result<(), &'static str> {
    let mut files = observations(lines.trim_end_matches('\r'))?;
    let manifest: Manifest =
        serde_json::from_slice(&files.remove("manifest.json").ok_or(BAD)?.body).map_err(|_| BAD)?;
    let app: Application =
        serde_json::from_slice(&files.get("application.json").ok_or(BAD)?.body).map_err(|_| BAD)?;
    if manifest.schema != "neuro-software-package-v1"
        || manifest.kind != "application"
        || files.len() != manifest.files.len()
        || app.schema != 1
        || app.entry != "otter.exe"
        || app.platform != "windows-x86_64"
        || app.version != format!("{}+windows.x64.stable", policy.version)
        || !files
            .get("otter.exe")
            .ok_or(BAD)?
            .digest
            .eq_ignore_ascii_case(exe)
        || !files
            .get("otter_live_hover_hook.dll")
            .ok_or(BAD)?
            .digest
            .eq_ignore_ascii_case(dll)
    {
        return Err(BAD);
    }
    let mut publisher = None;
    let mut payload = Vec::new();
    for file in &manifest.files {
        let observed = files.remove(&file.path).ok_or(BAD)?;
        if file.size != observed.size || file.sha256 != observed.digest {
            return Err(BAD);
        }
        if file.path == "publisher.json" {
            publisher = Some(observed.body);
        } else {
            payload.push((&file.path, file.size, &file.sha256));
        }
    }
    let (key, bytes) = match (policy.key, publisher) {
        (None, None) => return Ok(()),
        (Some(key), Some(bytes)) => (key, bytes),
        _ => return Err(UNTRUSTED),
    };
    let signed: Publisher = serde_json::from_slice(&bytes).map_err(|_| UNTRUSTED)?;
    if signed.schema != SCHEMA
        || signed.product != "otter"
        || signed.resource != policy.resource
        || &decode_key(&signed.key)? != key
        || signed.signature.len() != 88
    {
        return Err(UNTRUSTED);
    }
    let signature = STANDARD.decode(signed.signature).map_err(|_| UNTRUSTED)?;
    let message =
        serde_json::to_vec(&(SCHEMA, "otter", policy.resource, payload)).map_err(|_| BAD)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&message, &signature)
        .map_err(|_| UNTRUSTED)
}

#[cfg(test)]
#[path = "app_updater_publisher_tests.rs"]
mod tests;
