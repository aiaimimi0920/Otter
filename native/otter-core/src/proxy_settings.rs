//! Shared proxy wire model. Persistence and network transport have separate owners.
use serde::Serialize;

pub const MAX_PROXY_ADDRESS_LEN: usize = 256;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    System,
    Custom,
    Disabled,
}
crate::impl_json_enum! {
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
crate::impl_json_enum! {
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
crate::impl_json_object! {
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
