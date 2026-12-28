//! I/O-free application-settings editing boundary; update migrated naming/cache fields while preserving other JSON values and the old schema.
use crate::file_naming_settings::Settings;
use serde::Serialize;
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap as Map,
    io::{self, Write},
};

pub const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Document {
    root: Map<String, Box<RawValue>>,
    naming: Settings,
}
impl Default for Document {
    fn default() -> Self {
        let mut root = Map::new();
        otter_core::btree::raw_put(
            &mut root,
            "schemaVersion",
            RawValue::from_string("2".into()).unwrap(),
        );
        otter_core::btree::raw_put(
            &mut root,
            "displayLanguage",
            RawValue::from_string("\"en\"".into()).unwrap(),
        );
        Self {
            root,
            naming: Settings::default(),
        }
    }
}

pub(super) fn raw_value<T: Serialize + ?Sized>(value: &T) -> Result<Box<RawValue>, String> {
    otter_core::json_utf8::to_raw_value(value).map_err(|e| e.to_string())
}

fn is_json_object(raw: &RawValue) -> bool {
    raw.get().trim_start().starts_with('{')
}

fn parse_u64(raw: &RawValue) -> Option<u64> {
    serde_json::from_str(raw.get()).ok()
}

fn parse_string(raw: &RawValue) -> Option<String> {
    serde_json::from_str(raw.get()).ok()
}

impl Document {
    /// Existing profiles keep the original dark appearance until explicitly changed.
    pub fn ui_theme(&self) -> Result<neuro_mini_ui::theme::Preference, String> {
        use neuro_mini_ui::theme::Preference;
        let Some(raw) = self.root.get("uiTheme") else {
            return Ok(Preference::Dark);
        };
        match parse_string(raw).as_deref() {
            Some("system") => Ok(Preference::System),
            Some("dark") => Ok(Preference::Dark),
            Some("light") => Ok(Preference::Light),
            _ => Err("Invalid uiTheme".into()),
        }
    }

    pub fn set_ui_theme(&mut self, mode: neuro_mini_ui::theme::Preference) -> Result<(), String> {
        use neuro_mini_ui::theme::Preference;
        let value = match mode {
            Preference::System => "system",
            Preference::Light => "light",
            Preference::Dark => "dark",
        };
        otter_core::btree::raw_put(&mut self.root, "uiTheme", raw_value(value)?);
        Ok(())
    }

    /// OCR translation targets are independent from the application's display language.
    pub fn translation_options(&self) -> (&str, &str) {
        let language = match self
            .root
            .get("translationTargetLanguage")
            .and_then(|raw| parse_string(raw))
            .as_deref()
        {
            Some("en") => "en",
            _ => "zh-CN",
        };
        let provider = match self
            .root
            .get("translationProviderMode")
            .and_then(|raw| parse_string(raw))
            .as_deref()
        {
            Some("local") => "local",
            Some("gateway") => "gateway",
            _ => "auto",
        };
        (language, provider)
    }
    /// Do not read default directories or back up/reset corrupt files; callers explicitly present errors.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("App settings exceed 1 MiB".into());
        }
        let root: Map<String, Box<RawValue>> =
            crate::json_utf8::from_slice(bytes).map_err(|e| e.to_string())?;
        if let Some(version) = root.get("schemaVersion") {
            if !matches!(parse_u64(version), Some(1 | 2)) {
                return Err("Unsupported app settings schemaVersion".into());
            }
        }
        let naming = match root.get("fileNaming") {
            None => Settings::default(),
            Some(raw) if is_json_object(raw) => {
                serde_json::from_str(raw.get()).map_err(|e| e.to_string())?
            }
            Some(_) => return Err("fileNaming must be an object".into()),
        };
        naming
            .validate()
            .map_err(|e| format!("Invalid fileNaming: {e:?}"))?;
        let document = Self { root, naming };
        document.display_language()?;
        document.ui_theme()?;
        document.display_language_revision()?;
        document.last_display_language_request()?;
        document.last_display_language_receipt()?;
        document.shortcut_settings()?;
        document.pin_interaction()?;
        document.export_beautify_default()?;
        document.export_beautify_presets()?;
        document.tool_style_presets()?;
        document.ruler_options()?;
        document.pin_opacity_floor_locked()?;
        document.last_tool_profiles()?;
        document.local_runtime_prefs()?;
        Ok(document)
    }

    /// Old settings without this field retain Chinese; only new profiles default to English.
    pub fn display_language(&self) -> Result<crate::display_language::DisplayLanguage, String> {
        use crate::display_language::DisplayLanguage;
        match self.root.get("displayLanguage") {
            None => Ok(DisplayLanguage::SimplifiedChinese),
            Some(raw) => match parse_string(raw) {
                Some(value) => DisplayLanguage::parse_persisted(&value)
                    .ok_or_else(|| "Unsupported displayLanguage".into()),
                None => Err("displayLanguage must be a string".into()),
            },
        }
    }
    pub fn display_language_revision(&self) -> Result<u64, String> {
        match self.root.get("displayLanguageRevision") {
            None => Ok(0),
            Some(raw) => parse_u64(raw)
                .filter(|revision| *revision <= 9_007_199_254_740_991)
                .ok_or_else(|| "Invalid displayLanguageRevision".into()),
        }
    }
    pub fn last_display_language_request(&self) -> Result<Option<(String, String)>, String> {
        match (
            self.root.get("displayLanguageLastRequestId"),
            self.root.get("displayLanguageLastRequestSource"),
        ) {
            (None, None) => Ok(None),
            (Some(id), Some(source)) => match (parse_string(id), parse_string(source)) {
                (Some(id), Some(source))
                    if valid_request_field(&id, 128) && valid_request_field(&source, 2048) =>
                {
                    Ok(Some((id, source)))
                }
                _ => Err("Invalid display-language request identity".into()),
            },
            _ => Err("Invalid display-language request identity".into()),
        }
    }
    pub fn last_display_language_receipt(
        &self,
    ) -> Result<Option<(crate::display_language::DisplayLanguage, u64)>, String> {
        use crate::display_language::DisplayLanguage;
        let request = self.last_display_language_request()?;
        match (
            request,
            self.root.get("displayLanguageLastRequestLanguage"),
            self.root.get("displayLanguageLastRequestRevision"),
        ) {
            (None, None, None) => Ok(None),
            (Some(_), Some(language), Some(revision)) => {
                let language = parse_string(language)
                    .and_then(|value| DisplayLanguage::parse(&value))
                    .ok_or("Invalid display-language receipt language")?;
                let revision = parse_u64(revision)
                    .filter(|revision| *revision > 0 && *revision <= 9_007_199_254_740_991)
                    .ok_or("Invalid display-language receipt revision")?;
                if revision > self.display_language_revision()? {
                    return Err("Display-language receipt exceeds current revision".into());
                }
                Ok(Some((language, revision)))
            }
            _ => Err("Invalid display-language receipt".into()),
        }
    }
    pub fn set_display_language(
        &mut self,
        language: crate::display_language::DisplayLanguage,
        revision: u64,
        request: Option<(&str, &str)>,
    ) -> Result<(), String> {
        if revision > 9_007_199_254_740_991
            || (request.is_some() && revision == 0)
            || (request.is_none()
                && self
                    .last_display_language_receipt()?
                    .is_some_and(|(_, previous)| revision < previous))
            || request.is_some_and(|(id, source)| {
                !valid_request_field(id, 128) || !valid_request_field(source, 2048)
            })
        {
            return Err("Invalid display-language revision or request identity".into());
        }
        let code_raw = raw_value(language.code())?;
        let rev_raw = raw_value(&revision)?;
        // Local choices retain the last remote receipt so retries cannot undo a later choice.
        if let Some((id, source)) = request {
            let id_raw = raw_value(id)?;
            let src_raw = raw_value(source)?;
            otter_core::btree::raw_put(&mut self.root, "displayLanguageLastRequestId", id_raw);
            otter_core::btree::raw_put(&mut self.root, "displayLanguageLastRequestSource", src_raw);
            otter_core::btree::raw_put(
                &mut self.root,
                "displayLanguageLastRequestLanguage",
                code_raw.clone(),
            );
            otter_core::btree::raw_put(
                &mut self.root,
                "displayLanguageLastRequestRevision",
                rev_raw.clone(),
            );
        }
        otter_core::btree::raw_put(&mut self.root, "displayLanguage", code_raw);
        otter_core::btree::raw_put(&mut self.root, "displayLanguageRevision", rev_raw);
        Ok(())
    }

    pub fn naming(&self) -> &Settings {
        &self.naming
    }
    /// Deny by default without explicit trust; never promote a connection address or TLS root to an Art issuer pin.
    pub fn art_issuer_trust(&self) -> Result<crate::art_issuer_trust::Document, String> {
        let document = match self.root.get("artIssuerTrust") {
            None => crate::art_issuer_trust::Document::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        document.validate()?;
        Ok(document)
    }
    /// Only the explicit settings-confirmation path may call this; a network issuer response is not confirmation.
    pub fn set_art_issuer_trust(
        &mut self,
        document: crate::art_issuer_trust::Document,
    ) -> Result<(), String> {
        document.validate()?;
        otter_core::btree::raw_put(&mut self.root, "artIssuerTrust", raw_value(&document)?);
        Ok(())
    }
    /// Independent soft policy for close-time reclamation; do not apply temporary-file cache policy to the frozen library.
    pub fn recycle_policy(
        &self,
    ) -> Result<crate::session_library::recycle::policy::Policy, String> {
        use crate::session_library::recycle::policy::Policy;
        let policy: Policy = match self.root.get("cache") {
            None => Policy::default(),
            Some(raw) if is_json_object(raw) => {
                serde_json::from_str(raw.get()).map_err(|error| error.to_string())?
            }
            Some(_) => return Err("cache must be an object".into()),
        };
        policy.validate().map_err(str::to_owned)
    }
    /// Apply at startup; naming import/save preserves cache JSON without implicitly switching other runtime policies.
    pub fn cache_policy(&self) -> Result<crate::cache_policy::Policy, String> {
        let policy: crate::cache_policy::Policy = match self.root.get("cache") {
            None => crate::cache_policy::Policy::default(),
            Some(raw) if is_json_object(raw) => {
                serde_json::from_str(raw.get()).map_err(|error| error.to_string())?
            }
            Some(_) => return Err("cache must be an object".into()),
        };
        policy.validate().map_err(str::to_owned)
    }

    /// Validate before mutation; preserve unknown root/fileNaming fields and the version number.
    pub fn set_naming(&mut self, naming: Settings) -> Result<(), String> {
        naming
            .validate()
            .map_err(|e| format!("Invalid fileNaming: {e:?}"))?;
        let patch = raw_value(&naming)?;
        self.extend_object("fileNaming", &patch, "fileNaming must be an object")?;
        self.naming = naming;
        Ok(())
    }

    pub fn set_cache_policy(&mut self, policy: crate::cache_policy::Policy) -> Result<(), String> {
        policy.validate().map_err(str::to_owned)?;
        let patch = raw_value(&policy)?;
        self.extend_object("cache", &patch, "cache must be an object")
    }
    pub fn set_recycle_policy(
        &mut self,
        policy: crate::session_library::recycle::policy::Policy,
    ) -> Result<(), String> {
        policy.validate().map_err(str::to_owned)?;
        let patch = raw_value(&policy)?;
        self.extend_object("cache", &patch, "cache must be an object")
    }
    fn extend_object(
        &mut self,
        key: &str,
        patch: &RawValue,
        not_object_err: &str,
    ) -> Result<(), String> {
        let fields: Map<String, Box<RawValue>> =
            serde_json::from_str(patch.get()).map_err(|e| e.to_string())?;
        let mut target: Map<String, Box<RawValue>> = match self.root.get(key) {
            None => Map::new(),
            Some(existing) if is_json_object(existing) => {
                serde_json::from_str(existing.get()).map_err(|e| e.to_string())?
            }
            Some(_) => return Err(not_object_err.into()),
        };
        target.extend(fields);
        otter_core::btree::raw_put(&mut self.root, key, raw_value(&target)?);
        Ok(())
    }

    /// Enforce output capacity during serialization, before generating an unbounded expanded result.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut output = BoundedOutput(Vec::new());
        serde_json::to_writer(&mut output, &self.root).map_err(|e| e.to_string())?;
        Ok(output.0)
    }
}

fn valid_request_field(value: &str, limit: usize) -> bool {
    !value.is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}

#[path = "app_settings_shortcuts.rs"]
mod shortcuts;
pub use shortcuts::ShortcutSettings;
#[path = "app_settings_rulers.rs"]
mod rulers;
pub use rulers::RulerOptions;
#[path = "app_settings_beautify.rs"]
mod beautify;
#[path = "app_settings_beautify_presets.rs"]
mod beautify_presets;
#[path = "app_settings_network.rs"]
mod network;
pub use network::{
    LocalRuntimePrefs, LogLevel, ProxyMode, ProxyProtocol, ProxySettings, MAX_PROXY_ADDRESS_LEN,
};
#[path = "app_settings_pin_interaction.rs"]
mod pin_interaction;
#[path = "app_settings_pin_opacity.rs"]
mod pin_opacity;
pub(crate) use beautify::*;
pub(crate) use beautify_presets::*;
#[path = "app_settings_style_presets.rs"]
mod style_presets;
#[path = "app_settings_tool_profiles.rs"]
mod tool_profiles;

struct BoundedOutput(Vec<u8>);
impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES - self.0.len() {
            return Err(io::Error::other("App settings exceed 1 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "app_settings_document_tests.rs"]
mod tests;
