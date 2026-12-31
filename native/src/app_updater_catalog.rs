//! Public Windows stable feed, bound to one deployment-selected Otter resource.
use super::{
    http, is_allowed_release_url, parse_semver, publisher, verify_sha256, CheckOutcome,
    ProxySettings, ReleaseInfo, Staged, MAX_META_BYTES, RELEASES,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

const ORIGIN: &str = "https://assetlibrary.aiaimimi.com";
const BAD: &str = "Invalid Otter update feed";
const CONFIG: &str = "Invalid Otter update configuration";
const LARGE: u64 = 96_000_000;

#[cfg(test)]
#[path = "app_updater_catalog_tests.rs"]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    app: String,
    publisher: Option<[u8; 32]>,
    publication: String,
    digest: String,
    binding: Value,
}

fn uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == s)
}

fn version(s: &str) -> Result<(u64, u64, u64), String> {
    parse_semver(s)
        .filter(|(a, b, c)| !s.starts_with('v') && *a.max(b).max(c) < 1_000_000_000)
        .ok_or_else(|| BAD.into())
}

fn setting(key: &str) -> Result<Option<String>, String> {
    std::env::var_os(key)
        .map(|s| s.into_string().map_err(|_| CONFIG.to_string()))
        .transpose()
}

pub(super) fn check(
    current: &str,
    proxy: &ProxySettings,
    alive: &AtomicBool,
) -> Result<CheckOutcome, String> {
    let Some(app) = setting("LOOM_ASSET_LIBRARY_OTTER_APP_ID")? else {
        return Ok(CheckOutcome::NotConfigured);
    };
    let source = setting("LOOM_ASSET_LIBRARY_OTTER_APP_SOURCE")?;
    let host = setting("LOOM_ASSET_LIBRARY_OTTER_SOURCE_HOST")?;
    let key = setting("LOOM_ASSET_LIBRARY_OTTER_PUBLISHER_KEY")?;
    resolve(
        &app,
        key.as_deref(),
        source.as_deref().unwrap_or("r2"),
        host.as_deref(),
        current,
        |url, post| http::direct(url, proxy, MAX_META_BYTES, post, alive, None),
    )
}

fn resolve(
    app: &str,
    key: Option<&str>,
    source: &str,
    host: Option<&str>,
    current: &str,
    fetch: impl FnOnce(&str, Option<&str>) -> Result<Vec<u8>, String>,
) -> Result<CheckOutcome, String> {
    // The pin is local policy, never a suggestion from the remote feed or ZIP.
    let publisher = key
        .map(publisher::decode_key)
        .transpose()
        .map_err(|_| CONFIG)?;
    let (slug, resource) = app
        .split_once('.')
        .filter(|(s, id)| {
            s.len() <= 40
                && s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && uuid(id)
        })
        .ok_or(CONFIG)?;
    if !cfg!(target_arch = "x86_64") {
        return Err("Unsupported Otter update target".into());
    }
    let installed = version(current)?;
    let target = json!({"platform":"windows","arch":"x64","channel":"stable"});
    let body = match source {
        "r2" => fetch(
            &format!("{ORIGIN}/v1/catalog/apps/{app}/updates"),
            Some(&json!({"target":target,"hostVersion":current}).to_string()),
        )?,
        "external" => fetch(
            &format!("{ORIGIN}/v1/catalog/external-releases/otter/application"),
            None,
        )?,
        _ => return Err(CONFIG.into()),
    };
    let feed: Value = serde_json::from_slice(&body).map_err(|_| BAD)?;
    let (c, limit) = if source == "r2" {
        let items = feed["items"]
            .as_array()
            .filter(|rows| (1..=10).contains(&rows.len()))
            .ok_or(BAD)?;
        let row = &items[0];
        if feed["appId"] != app
            || feed["incomplete"] != false
            || feed["revision"].as_u64().unwrap_or(0) == 0
            || row["role"] != "host"
            || row["kind"] != "application"
            || row["resourceId"] != resource
        {
            return Err(BAD.into());
        }
        let available = row["status"] == "update_available";
        if let Some(plan) = feed.get("plan") {
            if plan["status"] != if available { "recheck_host" } else { "ready" }
                || (available && (items.len() != 1 || plan["order"] != json!([resource])))
            {
                return Err(BAD.into());
            }
        }
        if !available {
            if !matches!(row["status"].as_str(), Some("current" | "ahead"))
                || row.get("candidate").is_some()
            {
                return Err(BAD.into());
            }
            return Ok(CheckOutcome::UpToDate {
                current: current.into(),
                latest: current.into(),
            });
        }
        let c = &row["candidate"];
        if c["target"] != target
            || !c["versionId"].as_str().is_some_and(uuid)
            || c.get("sourceHost").is_some()
            || c.get("sourceBinding").is_some()
        {
            return Err(BAD.into());
        }
        let limit = match c["policy"].as_str() {
            Some("application-large-zip-format-v1") => LARGE,
            Some("application-zip-format-v1") => 8 * 1024 * 1024,
            _ => return Err(BAD.into()),
        };
        (c, limit)
    } else {
        if feed["schemaVersion"] != 1 || feed["product"] != "otter" || feed["kind"] != "application"
        {
            return Err(BAD.into());
        }
        if feed["status"] == "not_configured" && feed.get("items").is_none() {
            return Ok(CheckOutcome::NotConfigured);
        }
        let mut rows = feed["items"]
            .as_array()
            .filter(|rows| feed["status"] == "ready" && rows.len() <= 64)
            .ok_or(BAD)?
            .iter()
            .filter(|row| row["id"] == slug && row["target"] == "windows-x64");
        let Some(c) = rows.next() else {
            return Ok(CheckOutcome::NotConfigured);
        };
        let license = c["license"].as_str().ok_or(BAD)?;
        if rows.next().is_some()
            || c["resourceId"] != resource
            || c.as_object().is_none_or(|v| v.len() != 10)
            || license.len() > 64
            || !license
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !license
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".+_-".contains(&b))
        {
            return Err(BAD.into());
        }
        (c, LARGE)
    };
    let publication = c["publicationId"].as_str().filter(|s| uuid(s)).ok_or(BAD)?;
    let next = c["version"].as_str().ok_or(BAD)?;
    let digest = c["sha256"]
        .as_str()
        .filter(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
        .ok_or(BAD)?;
    let size = c["size"]
        .as_u64()
        .filter(|v| (4..=limit).contains(v))
        .ok_or(BAD)?;
    let url = if source == "r2" {
        let path = format!("/v1/catalog/{publication}/package");
        if c["download"] != json!({"mode":"public","contentPath":path}) {
            return Err(BAD.into());
        }
        format!("{ORIGIN}{path}")
    } else {
        external_url(c, next, host)?
    };
    if version(next)? <= installed {
        if source == "r2" {
            return Err(BAD.into());
        }
        return Ok(CheckOutcome::UpToDate {
            current: current.into(),
            latest: next.into(),
        });
    }
    Ok(CheckOutcome::Available(ReleaseInfo {
        tag: format!("v{next}"),
        version: next.into(),
        html_url: ORIGIN.into(),
        asset_name: Some("otter.zip".into()),
        asset_url: Some(url),
        asset_size: size,
        sha256_url: None,
        catalog: Some(Candidate {
            app: app.into(),
            publisher,
            publication: publication.into(),
            digest: digest.into(),
            binding: c.clone(),
        }),
    }))
}

fn external_url(c: &Value, next: &str, pinned: Option<&str>) -> Result<String, String> {
    let raw = c["url"].as_str().ok_or(BAD)?;
    if !raw.ends_with(".zip") || raw.len() > 2048 {
        return Err(BAD.into());
    }
    match c["source"].as_str() {
        Some("github")
            if raw.starts_with(&format!("{RELEASES}/download/v{next}/"))
                && is_allowed_release_url(raw) =>
        {
            ()
        }
        Some("https") => {
            let host = pinned.ok_or(CONFIG)?;
            let url = url::Url::parse(raw).map_err(|_| BAD)?;
            if !host.contains('.')
                || host.ends_with('.')
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
                || url.domain() != Some(host)
                || host == "github.com"
                || !raw.starts_with(&format!("https://{host}/"))
                || url.as_str() != raw
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(BAD.into());
            }
        }
        _ => return Err(BAD.into()),
    }
    Ok(raw.into())
}

pub(super) fn stage(
    info: &ReleaseInfo,
    alive: &AtomicBool,
    recheck: impl FnOnce() -> Result<CheckOutcome, String>,
    fetch: impl FnOnce(&str, usize) -> Result<Vec<u8>, String>,
) -> Result<Staged, String> {
    let candidate = info.catalog.as_ref().ok_or(BAD)?;
    if !matches!(recheck()?,CheckOutcome::Available(fresh) if &fresh == info) {
        return Err("Otter update changed; check again".into());
    }
    if !alive.load(Ordering::Acquire) {
        return Err("Update cancelled".into());
    }
    let bytes = fetch(
        info.asset_url.as_deref().ok_or(BAD)?,
        info.asset_size as usize,
    )?;
    if bytes.len() as u64 != info.asset_size || !alive.load(Ordering::Acquire) {
        return Err("Incomplete or cancelled download".into());
    }
    verify_sha256(&bytes, &candidate.digest)?;
    let (_, resource) = candidate.app.split_once('.').ok_or(BAD)?;
    Staged::prepare_catalog(
        &bytes,
        &candidate.digest,
        alive,
        publisher::Policy {
            resource,
            version: &info.version,
            key: candidate.publisher.as_ref(),
        },
    )
}
