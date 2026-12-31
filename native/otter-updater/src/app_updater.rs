//! AssetLibrary check, SHA-256 verification, ZIP staging, and detached self-replace updater
//! for standalone Windows Otter. Network transport lives in `app_updater_http`.
#[path = "app_updater_catalog.rs"]
mod catalog;
#[path = "app_updater_http.rs"]
mod http;
#[path = "app_updater_owner.rs"]
mod owner;
#[path = "app_updater_publisher.rs"]
mod publisher;

pub use http::body::{DownloadBytes, DownloadProgress};
pub use http::is_allowed_release_url;
use otter_core::proxy_settings::ProxySettings;
use sha2::{Digest, Sha256};
#[path = "app_updater_stage.rs"]
mod stage;
pub use stage::Staged;
use std::sync::atomic::{AtomicBool, Ordering};

const RELEASES: &str = "https://github.com/aiaimimi0920/Otter/releases";
const LATEST_API_URL: &str = "https://api.github.com/repos/aiaimimi0920/Otter/releases/latest";
const MAX_META_BYTES: usize = 512 * 1024;
const MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub html_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub sha256_url: Option<String>,
    pub asset_size: u64,
    pub(crate) catalog: Option<catalog::Candidate>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    ManagedByLoom,
    NotConfigured,
    UpToDate { current: String, latest: String },
    Available(ReleaseInfo),
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let core = raw.strip_prefix('v').unwrap_or(raw);
    let mut parts = core.split('.');
    let mut number = || {
        let part = parts.next()?;
        if (part.starts_with('0') && part.len() > 1) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    };
    let version = (number()?, number()?, number()?);
    parts.next().is_none().then_some(version)
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

impl ReleaseInfo {
    // Model the About panel without exposing catalog policy to the host.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture() -> Self {
        let name = "Otter-native-0.4.0-windows-x64.zip";
        Self {
            tag: "v0.4.0".into(),
            version: "0.4.0".into(),
            html_url: format!("{RELEASES}/tag/v0.4.0"),
            asset_name: Some(name.into()),
            asset_url: Some(format!("{RELEASES}/download/v0.4.0/{name}")),
            sha256_url: None,
            catalog: None,
            asset_size: 1024,
        }
    }

    fn validated_assets(&self, current: &str) -> Result<(&str, &str, &str), String> {
        let error = "Missing or invalid Windows update assets";
        let name = self.asset_name.as_deref().ok_or(error)?;
        let url = self.asset_url.as_deref().ok_or(error)?;
        let sha = self.sha256_url.as_deref().ok_or(error)?;
        if self.tag != format!("v{}", self.version)
            || !is_newer(current, &self.tag)
            || !self.matches_name(name)
            || !(1..=MAX_ARCHIVE_BYTES as u64).contains(&self.asset_size)
            || url != format!("{RELEASES}/download/{}/{name}", self.tag)
            || sha != format!("{url}.sha256")
        {
            return Err(error.into());
        }
        Ok((name, url, sha))
    }

    fn matches_name(&self, name: &str) -> bool {
        [&self.tag, &self.version]
            .into_iter()
            .any(|v| name == format!("Otter-native-{v}-windows-x64.zip"))
    }
}

pub fn parse_latest_release(
    current_version: &str,
    json_bytes: &[u8],
) -> Result<CheckOutcome, String> {
    let root: serde_json::Value =
        serde_json::from_slice(json_bytes).map_err(|_| "Invalid GitHub release JSON".to_owned())?;
    let tag = root
        .get("tag_name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Release missing tag_name".to_owned())?
        .to_owned();
    if !tag.starts_with('v')
        || parse_semver(&tag).is_none()
        || parse_semver(current_version).is_none()
        || ["draft", "prerelease"]
            .iter()
            .any(|key| root.get(key).is_some_and(|v| v != false))
    {
        return Err("Invalid stable release version".into());
    }
    let version = tag[1..].to_owned();
    if !is_newer(current_version, &tag) {
        return Ok(CheckOutcome::UpToDate {
            current: current_version.to_owned(),
            latest: version,
        });
    }
    let assets = root["assets"].as_array().ok_or("Missing release assets")?;
    let mut info = ReleaseInfo {
        html_url: format!("{RELEASES}/tag/{tag}"),
        tag,
        version,
        asset_name: None,
        asset_url: None,
        sha256_url: None,
        asset_size: 0,
        catalog: None,
    };
    for asset in assets {
        let Some(name) = asset["name"].as_str() else {
            continue;
        };
        if info.matches_name(name) {
            if info.asset_name.is_some() {
                return Err("Ambiguous archive".into());
            }
            info.asset_name = Some(name.into());
            info.asset_url = asset["browser_download_url"].as_str().map(String::from);
            info.asset_size = asset["size"].as_u64().ok_or("Missing archive size")?;
        }
    }
    if let Some(name) = &info.asset_name {
        let sha_name = format!("{name}.sha256");
        let mut matches = assets.iter().filter(|a| a["name"] == sha_name);
        info.sha256_url = matches
            .next()
            .and_then(|a| a["browser_download_url"].as_str())
            .map(String::from);
        if matches.next().is_some() {
            return Err("Ambiguous archive digest".into());
        }
    }
    info.validated_assets(current_version)?;
    Ok(CheckOutcome::Available(info))
}

pub fn parse_expected_sha256(text: &str, asset_name: &str) -> Option<String> {
    let mut fields = text.split_ascii_whitespace();
    let hash = fields.next()?;
    let file = fields.next()?;
    (fields.next().is_none()
        && file.strip_prefix('*').unwrap_or(file) == asset_name
        && hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit()))
    .then(|| hash.to_ascii_lowercase())
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let actual: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual.eq_ignore_ascii_case(expected_hex.trim()) {
        Ok(())
    } else {
        Err("Update archive SHA-256 verification failed".into())
    }
}

pub fn check_latest(
    current_version: &str,
    proxy: &ProxySettings,
    alive: &AtomicBool,
) -> Result<CheckOutcome, String> {
    if !alive.load(Ordering::Acquire) {
        return Err("Update cancelled".into());
    }
    let owner = owner::Owner::local()?;
    if owner.managed()? {
        return Ok(CheckOutcome::ManagedByLoom);
    }
    let outcome = catalog::check(current_version, proxy, alive)?;
    if owner.managed()? {
        return Ok(CheckOutcome::ManagedByLoom);
    }
    Ok(outcome)
}

pub fn download_and_stage_update(
    info: &ReleaseInfo,
    proxy: &ProxySettings,
    alive: &AtomicBool,
    progress: &DownloadProgress,
) -> Result<Staged, String> {
    let owner = owner::Owner::local()?;
    let guard = owner.lock()?;
    let staged = catalog::stage(
        info,
        alive,
        || catalog::check(env!("CARGO_PKG_VERSION"), proxy, alive),
        |url, size| {
            owner.standalone()?;
            if is_allowed_release_url(url) {
                http::https_get(url, proxy, size, false, alive, Some(progress))
            } else {
                http::direct(url, proxy, size, None, alive, Some(progress))
            }
        },
    )?;
    owner.standalone()?;
    Ok(staged.retain_lock(guard))
}

#[cfg(test)]
fn stage_release(
    info: &ReleaseInfo,
    proxy: &ProxySettings,
    alive: &AtomicBool,
    current: &str,
    progress: &DownloadProgress,
) -> Result<Staged, String> {
    let (name, url, sha_url) = info.validated_assets(current)?;
    let sha = http::https_get(sha_url, proxy, MAX_META_BYTES, false, alive, None)?;
    let expected = parse_expected_sha256(
        std::str::from_utf8(&sha).map_err(|_| "Invalid manifest")?,
        name,
    )
    .ok_or("Missing archive digest")?;
    // Count only payload from the final ZIP response, not metadata or redirects.
    let bytes = http::https_get(
        url,
        proxy,
        info.asset_size as usize,
        false,
        alive,
        Some(progress),
    )?;
    if bytes.len() as u64 != info.asset_size || !alive.load(Ordering::Acquire) {
        return Err("Incomplete or cancelled download".into());
    }
    verify_sha256(&bytes, &expected)?;
    Staged::prepare(&bytes, &expected, alive)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_checks_reject_cancelled_requests_and_optionally_stage_public_zip_without_launch() {
        let proxy = ProxySettings::default();
        assert!(check_latest("0.0.0", &proxy, &AtomicBool::new(false)).is_err());
        if std::env::var_os("OTTER_TEST_PUBLIC_RELEASE").as_deref()
            != Some(std::ffi::OsStr::new("1"))
        {
            return;
        }
        let alive = AtomicBool::new(true);
        let bytes =
            http::https_get(LATEST_API_URL, &proxy, MAX_META_BYTES, true, &alive, None).unwrap();
        let CheckOutcome::Available(info) = parse_latest_release("0.0.0", &bytes).unwrap() else {
            panic!("no stable release")
        };
        let staged =
            stage_release(&info, &proxy, &alive, "0.0.0", &DownloadProgress::default()).unwrap();
        eprintln!(
            "Verified and extracted {} ({} bytes); not launched",
            info.tag, info.asset_size
        );
        drop(staged);
    }

    #[test]
    fn release_requires_same_tag_archive_size_and_unique_named_digest() {
        for version in [
            "v1.2.0+build",
            "v1.02.3",
            "v1.2.3-rc",
            "v1.2.+3",
            "v1.2.3/other",
        ] {
            assert!(parse_semver(version).is_none());
        }
        let name = "Otter-native-v1.2.3-windows-x64.zip";
        let url = format!("{RELEASES}/download/v1.2.3/{name}");
        let mut root = serde_json::json!({"tag_name":"v1.2.3", "assets":[
            {"name":name, "size":42,"browser_download_url":url},
            {"name":format!("{name}.sha256"),"browser_download_url":format!("{url}.sha256")}
        ]});
        let parse = |v: &serde_json::Value| parse_latest_release("1.0.0", v.to_string().as_bytes());
        let CheckOutcome::Available(mut info) = parse(&root).unwrap() else {
            panic!()
        };
        info.asset_size = MAX_ARCHIVE_BYTES as u64 + 1;
        assert!(info.validated_assets("1.0.0").is_err());
        root["assets"][0]["browser_download_url"] = url.replace("Otter/", "Other/").into();
        assert!(parse(&root).is_err());
        root["assets"][0]["browser_download_url"] = url.into();
        root["assets"].as_array_mut().unwrap().pop();
        assert!(parse(&root).is_err());
        let hash = "a".repeat(64);
        for bad in [
            hash.clone(),
            format!("{hash} ../{name}"),
            format!("{hash} {name}\n{hash} {name}"),
        ] {
            assert!(parse_expected_sha256(&bad, name).is_none());
        }
    }

    #[test]
    fn semver_host_allowlist_release_parsing_and_sha256_verification() {
        assert_eq!(parse_semver("v0.3.9"), Some((0, 3, 9)));
        assert_eq!(parse_semver("0.3.8"), Some((0, 3, 8)));
        assert!(is_newer("0.3.8", "v0.3.9"));
        assert!(!is_newer("0.3.8", "v0.3.8"));
        assert!(!is_newer("0.3.8", "v0.3.7"));

        assert!(is_allowed_release_url(LATEST_API_URL));
        assert!(is_allowed_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo.zip"
        ));
        assert!(!is_allowed_release_url(
            "http://github.com/aiaimimi0920/Otter"
        ));
        assert!(!is_allowed_release_url(
            "https://evil.example.com/Otter.zip"
        ));

        let sample = br#"{
            "tag_name": "v0.4.0",
            "html_url": "https://github.com/aiaimimi0920/Otter/releases/tag/v0.4.0",
            "assets": [
                {
                    "name": "Otter-native-0.4.0-windows-x64.zip",
                    "browser_download_url": "https://github.com/aiaimimi0920/Otter/releases/download/v0.4.0/Otter-native-0.4.0-windows-x64.zip",
                    "size": 1234567
                },
                {
                    "name": "Otter-native-0.4.0-windows-x64.zip.sha256",
                    "browser_download_url": "https://github.com/aiaimimi0920/Otter/releases/download/v0.4.0/Otter-native-0.4.0-windows-x64.zip.sha256",
                    "size": 110
                }
            ]
        }"#;
        let CheckOutcome::Available(info) = parse_latest_release("0.3.8", sample).unwrap() else {
            panic!("expected available release");
        };
        assert_eq!(info.version, "0.4.0");
        assert_eq!(
            info.asset_name.as_deref(),
            Some("Otter-native-0.4.0-windows-x64.zip")
        );
        assert!(info.sha256_url.is_some());
        assert!(matches!(
            parse_latest_release("0.4.0", sample).unwrap(),
            CheckOutcome::UpToDate { .. }
        ));

        let payload = b"otter-update-bytes";
        let digest: String = Sha256::digest(payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let manifest = format!("{digest} *Otter-native-0.4.0-windows-x64.zip\n");
        let parsed =
            parse_expected_sha256(&manifest, "Otter-native-0.4.0-windows-x64.zip").unwrap();
        assert!(verify_sha256(payload, &parsed).is_ok());
        assert!(verify_sha256(b"tampered", &parsed).is_err());

        let mut chunked: &[u8] = b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        assert_eq!(
            http::read_chunked(&mut chunked, 64).unwrap(),
            b"hello world"
        );
        let mut big: &[u8] = b"a\r\n0123456789\r\n0\r\n\r\n";
        assert!(http::read_chunked(&mut big, 4).is_err());
    }
}
