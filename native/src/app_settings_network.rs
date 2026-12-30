//! Additive local network-proxy and diagnostic log-level preferences for standalone Otter.
//! Absent keys default cleanly (`System` proxy, `Info` log level) without bumping schemaVersion.
use super::{raw_value, Document};
use serde::Serialize;

const PROXY_KEY: &str = "networkProxy";
const LOG_KEY: &str = "logLevel";
const CLOSE_TO_TRAY_KEY: &str = "closeToTray";
const AUTO_UPDATE_KEY: &str = "autoUpdate";
const INTERACTION_EXTRAS_KEY: &str = "interactionExtras";
const QUICK_ACCESS_KEY: &str = "quickAccess";
const AUTO_ZOOM_KEY: &str = "autoZoom";
const LONG_CAPTURE_KEY: &str = "longCapture";
const DELAY_CAPTURE_KEY: &str = "delayCapture";
const STEP_CAPTURE_KEY: &str = "stepCapture";
const VAULT_EXPORT_KEY: &str = "vaultExport";
const AI_VISION_KEY: &str = "aiVision";
pub const MAX_PROXY_ADDRESS_LEN: usize = 256;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    System,
    Custom,
    Disabled,
}
otter_core::impl_json_enum! {
    for ProxyMode {
        "system" => System,
        "custom" => Custom,
        "disabled" => Disabled,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyProtocol {
    #[default]
    Http,
    Https,
    Socks5,
}
otter_core::impl_json_enum! {
    for ProxyProtocol {
        "http" => Http,
        "https" => Https,
        "socks5" => Socks5,
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxySettings {
    pub mode: ProxyMode,
    pub protocol: ProxyProtocol,
    pub address: String,
}
otter_core::impl_json_object! {
    for ProxySettings (deny_unknown) {
        def "mode" => mode: ProxyMode,
        def "protocol" => protocol: ProxyProtocol,
        def "address" => address: String,
    }
}

impl ProxySettings {
    pub fn validate(&self) -> Result<(), String> {
        let addr = &self.address;
        if addr.is_empty() && self.mode != ProxyMode::Custom {
            return Ok(());
        }
        let valid = addr.len() <= MAX_PROXY_ADDRESS_LEN
            && addr.rsplit_once(':').is_some_and(|(host, port)| {
                let valid_host =
                    if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                        ip.parse::<std::net::Ipv6Addr>().is_ok()
                    } else if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                        host.parse::<std::net::Ipv4Addr>().is_ok()
                    } else {
                        host.len() <= 253
                            && host.split('.').all(|label| {
                                (1..=63).contains(&label.len())
                                    && !label.starts_with('-')
                                    && !label.ends_with('-')
                                    && label
                                        .bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                            })
                    };
                valid_host
                    && port.bytes().all(|b| b.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|p| p != 0)
            });
        if !valid {
            return Err("Invalid proxy host or port".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    #[default]
    Info,
    Debug,
}
otter_core::impl_json_enum! {
    for LogLevel {
        "info" => Info,
        "debug" => Debug,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRuntimePrefs {
    pub proxy: ProxySettings,
    pub log_level: LogLevel,
    pub close_to_tray: bool,
    pub auto_update: bool,
    pub interactions: otter_core::wave2_prefs::InteractionExtras,
    pub quick_access: otter_core::wave3_prefs::QuickAccessPrefs,
    pub auto_zoom: otter_core::wave3_prefs::AutoZoomPrefs,
    pub long_capture: otter_core::wave3_prefs::LongCapturePrefs,
    pub delay_capture: otter_core::wave3_prefs::DelayCapturePrefs,
    pub step_capture: otter_core::wave3_prefs::StepCapturePrefs,
    pub vault_export: otter_core::wave3_prefs::VaultExportPrefs,
    pub ai_vision: otter_core::wave3_prefs::AiVisionPrefs,
}

impl Default for LocalRuntimePrefs {
    fn default() -> Self {
        Self {
            proxy: ProxySettings::default(),
            log_level: LogLevel::Info,
            close_to_tray: true,
            auto_update: false,
            interactions: Default::default(),
            quick_access: Default::default(),
            auto_zoom: Default::default(),
            long_capture: Default::default(),
            delay_capture: Default::default(),
            step_capture: Default::default(),
            vault_export: Default::default(),
            ai_vision: Default::default(),
        }
    }
}

impl LocalRuntimePrefs {
    pub fn validate(&self) -> Result<(), String> {
        self.proxy.validate()?;
        self.quick_access.validate().map_err(str::to_owned)?;
        self.auto_zoom.validate().map_err(str::to_owned)?;
        self.long_capture.validate().map_err(str::to_owned)?;
        self.delay_capture.validate().map_err(str::to_owned)?;
        self.step_capture.validate().map_err(str::to_owned)?;
        self.vault_export.validate().map_err(str::to_owned)?;
        self.ai_vision.validate().map_err(str::to_owned)
    }
}

impl Document {
    pub fn network_proxy(&self) -> Result<ProxySettings, String> {
        let settings: ProxySettings = match self.root.get(PROXY_KEY) {
            None => ProxySettings::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        settings.validate()?;
        Ok(settings)
    }

    pub fn set_network_proxy(&mut self, settings: ProxySettings) -> Result<(), String> {
        settings.validate()?;
        otter_core::btree::raw_put(&mut self.root, PROXY_KEY, raw_value(&settings)?);
        Ok(())
    }

    pub fn log_level(&self) -> Result<LogLevel, String> {
        match self.root.get(LOG_KEY) {
            None => Ok(LogLevel::default()),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string()),
        }
    }

    pub fn set_log_level(&mut self, level: LogLevel) -> Result<(), String> {
        otter_core::btree::raw_put(&mut self.root, LOG_KEY, raw_value(&level)?);
        Ok(())
    }

    pub fn close_to_tray(&self) -> Result<bool, String> {
        match self.root.get(CLOSE_TO_TRAY_KEY) {
            None => Ok(true),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string()),
        }
    }

    pub fn set_close_to_tray(&mut self, enabled: bool) -> Result<(), String> {
        otter_core::btree::raw_put(&mut self.root, CLOSE_TO_TRAY_KEY, raw_value(&enabled)?);
        Ok(())
    }

    pub fn auto_update(&self) -> Result<bool, String> {
        match self.root.get(AUTO_UPDATE_KEY) {
            None => Ok(false),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string()),
        }
    }

    pub fn set_auto_update(&mut self, enabled: bool) -> Result<(), String> {
        otter_core::btree::raw_put(&mut self.root, AUTO_UPDATE_KEY, raw_value(&enabled)?);
        Ok(())
    }

    pub fn interaction_extras(&self) -> Result<otter_core::wave2_prefs::InteractionExtras, String> {
        match self.root.get(INTERACTION_EXTRAS_KEY) {
            None => Ok(Default::default()),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string()),
        }
    }

    pub fn set_interaction_extras(
        &mut self,
        extras: otter_core::wave2_prefs::InteractionExtras,
    ) -> Result<(), String> {
        otter_core::btree::raw_put(&mut self.root, INTERACTION_EXTRAS_KEY, raw_value(&extras)?);
        Ok(())
    }

    pub fn quick_access_prefs(&self) -> Result<otter_core::wave3_prefs::QuickAccessPrefs, String> {
        let prefs: otter_core::wave3_prefs::QuickAccessPrefs = match self.root.get(QUICK_ACCESS_KEY)
        {
            None => Default::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_quick_access_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::QuickAccessPrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, QUICK_ACCESS_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn auto_zoom_prefs(&self) -> Result<otter_core::wave3_prefs::AutoZoomPrefs, String> {
        let prefs: otter_core::wave3_prefs::AutoZoomPrefs = match self.root.get(AUTO_ZOOM_KEY) {
            None => Default::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_auto_zoom_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::AutoZoomPrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, AUTO_ZOOM_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn delay_capture_prefs(
        &self,
    ) -> Result<otter_core::wave3_prefs::DelayCapturePrefs, String> {
        let prefs: otter_core::wave3_prefs::DelayCapturePrefs =
            match self.root.get(DELAY_CAPTURE_KEY) {
                None => Default::default(),
                Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
            };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_delay_capture_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::DelayCapturePrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, DELAY_CAPTURE_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn long_capture_prefs(&self) -> Result<otter_core::wave3_prefs::LongCapturePrefs, String> {
        let prefs: otter_core::wave3_prefs::LongCapturePrefs = match self.root.get(LONG_CAPTURE_KEY)
        {
            None => Default::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_long_capture_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::LongCapturePrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, LONG_CAPTURE_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn step_capture_prefs(&self) -> Result<otter_core::wave3_prefs::StepCapturePrefs, String> {
        let prefs: otter_core::wave3_prefs::StepCapturePrefs = match self.root.get(STEP_CAPTURE_KEY)
        {
            None => Default::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_step_capture_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::StepCapturePrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, STEP_CAPTURE_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn vault_export_prefs(&self) -> Result<otter_core::wave3_prefs::VaultExportPrefs, String> {
        let prefs: otter_core::wave3_prefs::VaultExportPrefs = match self.root.get(VAULT_EXPORT_KEY)
        {
            None => Default::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_vault_export_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::VaultExportPrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, VAULT_EXPORT_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn ai_vision_prefs(&self) -> Result<otter_core::wave3_prefs::AiVisionPrefs, String> {
        let prefs: otter_core::wave3_prefs::AiVisionPrefs = match self.root.get(AI_VISION_KEY) {
            None => Default::default(),
            Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        };
        prefs.validate().map_err(str::to_owned)?;
        Ok(prefs)
    }

    pub fn set_ai_vision_prefs(
        &mut self,
        prefs: otter_core::wave3_prefs::AiVisionPrefs,
    ) -> Result<(), String> {
        prefs.validate().map_err(str::to_owned)?;
        otter_core::btree::raw_put(&mut self.root, AI_VISION_KEY, raw_value(&prefs)?);
        Ok(())
    }

    pub fn local_runtime_prefs(&self) -> Result<LocalRuntimePrefs, String> {
        Ok(LocalRuntimePrefs {
            proxy: self.network_proxy()?,
            log_level: self.log_level()?,
            close_to_tray: self.close_to_tray()?,
            auto_update: self.auto_update()?,
            interactions: self.interaction_extras()?,
            quick_access: self.quick_access_prefs()?,
            auto_zoom: self.auto_zoom_prefs()?,
            long_capture: self.long_capture_prefs()?,
            delay_capture: self.delay_capture_prefs()?,
            step_capture: self.step_capture_prefs()?,
            vault_export: self.vault_export_prefs()?,
            ai_vision: self.ai_vision_prefs()?,
        })
    }

    pub fn set_local_runtime_prefs(&mut self, prefs: LocalRuntimePrefs) -> Result<(), String> {
        // A rejected later section must not leave unrelated preference changes behind.
        prefs.validate()?;
        self.set_network_proxy(prefs.proxy)?;
        self.set_log_level(prefs.log_level)?;
        self.set_close_to_tray(prefs.close_to_tray)?;
        self.set_auto_update(prefs.auto_update)?;
        self.set_interaction_extras(prefs.interactions)?;
        self.set_quick_access_prefs(prefs.quick_access)?;
        self.set_auto_zoom_prefs(prefs.auto_zoom)?;
        self.set_long_capture_prefs(prefs.long_capture)?;
        self.set_delay_capture_prefs(prefs.delay_capture)?;
        self.set_step_capture_prefs(prefs.step_capture)?;
        self.set_vault_export_prefs(prefs.vault_export)?;
        self.set_ai_vision_prefs(prefs.ai_vision)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "app_settings_network_tests.rs"]
mod tests;
