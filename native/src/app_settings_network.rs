//! Additive local network-proxy and diagnostic log-level preferences for standalone Otter.
//! Absent keys default cleanly (`System` proxy, `Info` log level) without bumping schemaVersion.
use super::{raw_value, Document};
use serde::Serialize;

const PROXY_KEY: &str = "networkProxy";
const LOG_KEY: &str = "logLevel";
const CLOSE_TO_TRAY_KEY: &str = "closeToTray";
const AUTO_UPDATE_KEY: &str = "autoUpdate";
const INTERACTION_EXTRAS_KEY: &str = "interactionExtras";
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
}

impl Default for LocalRuntimePrefs {
    fn default() -> Self {
        Self {
            proxy: ProxySettings::default(),
            log_level: LogLevel::Info,
            close_to_tray: true,
            auto_update: false,
            interactions: Default::default(),
        }
    }
}

impl LocalRuntimePrefs {
    pub fn validate(&self) -> Result<(), String> {
        self.proxy.validate()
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

    pub fn local_runtime_prefs(&self) -> Result<LocalRuntimePrefs, String> {
        Ok(LocalRuntimePrefs {
            proxy: self.network_proxy()?,
            log_level: self.log_level()?,
            close_to_tray: self.close_to_tray()?,
            auto_update: self.auto_update()?,
            interactions: self.interaction_extras()?,
        })
    }

    pub fn set_local_runtime_prefs(&mut self, prefs: LocalRuntimePrefs) -> Result<(), String> {
        self.set_network_proxy(prefs.proxy)?;
        self.set_log_level(prefs.log_level)?;
        self.set_close_to_tray(prefs.close_to_tray)?;
        self.set_auto_update(prefs.auto_update)?;
        self.set_interaction_extras(prefs.interactions)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_proxy_credentials_and_invalid_authorities_even_when_inactive() {
        for mode in [ProxyMode::Custom, ProxyMode::System, ProxyMode::Disabled] {
            for address in [
                "user:secret@example.com:443",
                "host/path:80",
                "host:0",
                "host:+1",
                "host:65536",
                "host:80\r",
                "::1:80",
                "1.2.3.999:80",
            ] {
                let mut doc = Document::decode(b"{}").unwrap();
                let bad = ProxySettings {
                    mode,
                    address: address.into(),
                    ..Default::default()
                };
                assert!(doc.set_network_proxy(bad).is_err());
                assert_eq!(doc.network_proxy().unwrap(), ProxySettings::default());
            }
        }
        for address in ["[::1]:3128", "localhost:1080", "my-proxy.test:8443"] {
            assert!(ProxySettings {
                mode: ProxyMode::Custom,
                address: address.into(),
                ..Default::default()
            }
            .validate()
            .is_ok());
        }
    }

    #[test]
    fn network_proxy_and_log_level_round_trip_and_reject_invalid_custom_address() {
        let mut doc = Document::decode(br#"{"foreign":{"keep":true}}"#).unwrap();
        assert_eq!(doc.network_proxy().unwrap(), ProxySettings::default());
        assert_eq!(doc.log_level().unwrap(), LogLevel::Info);
        assert!(doc.close_to_tray().unwrap());
        assert!(!doc.auto_update().unwrap());

        let custom = ProxySettings {
            mode: ProxyMode::Custom,
            protocol: ProxyProtocol::Socks5,
            address: "127.0.0.1:7890".into(),
        };
        doc.set_local_runtime_prefs(LocalRuntimePrefs {
            proxy: custom.clone(),
            log_level: LogLevel::Debug,
            close_to_tray: false,
            auto_update: true,
            interactions: Default::default(),
        })
        .unwrap();
        let reloaded = Document::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(reloaded.network_proxy().unwrap(), custom);
        assert_eq!(reloaded.log_level().unwrap(), LogLevel::Debug);
        assert!(!reloaded.close_to_tray().unwrap());
        assert!(reloaded.auto_update().unwrap());

        let bad = ProxySettings {
            mode: ProxyMode::Custom,
            protocol: ProxyProtocol::Http,
            address: "no-port".into(),
        };
        assert!(doc.set_network_proxy(bad).is_err());
    }
}
