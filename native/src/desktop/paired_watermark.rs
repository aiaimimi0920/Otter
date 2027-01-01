//! Strict visible-watermark wire contract. The invisible layer is local and is not reported.
pub(crate) mod profile;

use super::export::watermark::Settings;
use serde::Serialize;

pub(crate) const PROTOCOL: &str = "neuro.otter.watermark.v1";
pub(crate) const MAX_JSON: usize = 8 * 1024;
pub(crate) const TTL: u64 = 15_000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Mark {
    pub(in crate::desktop::paired_watermark) enabled: bool,
    pub(in crate::desktop::paired_watermark) pattern: String,
    pub(in crate::desktop::paired_watermark) position: u8,
    pub(in crate::desktop::paired_watermark) angle: i16,
    pub(in crate::desktop::paired_watermark) step: [u32; 2],
    pub(in crate::desktop::paired_watermark) size: u8,
    pub(in crate::desktop::paired_watermark) rgb: u32,
    pub(in crate::desktop::paired_watermark) opacity: u8,
}
otter_core::impl_json_object! {
    for Mark (deny_unknown) {
        req "enabled" => enabled: bool,
        req "pattern" => pattern: String,
        req "position" => position: u8,
        req "angle" => angle: i16,
        req "step" => step: [u32; 2],
        req "size" => size: u8,
        req "rgb" => rgb: u32,
        req "opacity" => opacity: u8,
    }
}

impl From<&Settings> for Mark {
    fn from(s: &Settings) -> Self {
        Self {
            enabled: s.enabled,
            pattern: s.pattern.clone(),
            position: s.position,
            angle: s.angle,
            step: s.step,
            size: s.size,
            rgb: s.rgb,
            opacity: s.opacity,
        }
    }
}

impl Mark {
    fn valid(&self) -> bool {
        Settings {
            enabled: self.enabled,
            pattern: self.pattern.clone(),
            position: self.position,
            angle: self.angle,
            step: self.step,
            size: self.size,
            rgb: self.rgb,
            opacity: self.opacity,
            invisible: Default::default(),
        }
        .valid()
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Snapshot {
    pub revision: String,
    pub mark: Mark,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outcome {
    pub request_id: String,
    pub status: &'static str,
    pub applied_revision: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Intent {
    pub request_id: String,
    receiver_generation: String,
    pub expected_revision: String,
    pub valid_for_ms: u64,
    pub mark: Mark,
}
otter_core::impl_json_object! {
    for Intent (deny_unknown) {
        req "requestId" => request_id: String,
        req "receiverGeneration" => receiver_generation: String,
        req "expectedRevision" => expected_revision: String,
        req "validForMs" => valid_for_ms: u64,
        req "mark" => mark: Mark,
    }
}

#[derive(Debug)]
pub(crate) struct Delivery {
    protocol: String,
    loom_id: String,
    device_id: String,
    pub receiver_generation: String,
    pub request: Option<Intent>,
}
otter_core::impl_json_object! {
    for Delivery (deny_unknown) {
        req "protocol" => protocol: String,
        req "loomId" => loom_id: String,
        req "deviceId" => device_id: String,
        req "receiverGeneration" => receiver_generation: String,
        def "request" => request: Option<Intent>,
    }
}

impl Delivery {
    pub(crate) fn parse(
        bytes: &[u8],
        loom: &str,
        device: &str,
        generation: Option<&str>,
    ) -> Option<Self> {
        use crate::loom_locale_protocol::identifier;
        let value: Self = crate::json_utf8::from_slice(bytes).ok()?;
        (value.protocol == PROTOCOL
            && value.loom_id == loom
            && value.device_id == device
            && identifier(&value.receiver_generation)
            && generation.is_none_or(|g| g == value.receiver_generation)
            && value.request.as_ref().is_none_or(|r| {
                generation.is_some()
                    && identifier(&r.request_id)
                    && r.receiver_generation == value.receiver_generation
                    && r.expected_revision.len() == 64
                    && r.expected_revision
                        .bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                    && (1..=TTL).contains(&r.valid_for_ms)
                    && r.mark.valid()
            }))
        .then_some(value)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Exchange {
    pub generation: Option<String>,
    // Keep the exact post-publication observation paired with its receipt for idempotent retry.
    pub completed: Option<(Outcome, Option<Snapshot>)>,
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
mod local_watermark_roundtrip_tests {
    use super::profile::write_local_settings;
    use crate::desktop::export::watermark::Settings as WatermarkSettings;
    use otter_core::invisible_watermark::{Algorithm, Config as InvisibleConfig, Strength};

    #[test]
    fn local_watermark_write_round_trips_both_visible_and_invisible_config() {
        let dir = std::env::temp_dir().join(format!("otter-wm-local-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let desired = WatermarkSettings {
            enabled: true,
            pattern: "Otter {date}".into(),
            position: 0,
            angle: -20,
            step: [180, 120],
            size: 28,
            rgb: 0x38BDF8,
            opacity: 45,
            invisible: InvisibleConfig {
                enabled: true,
                algorithm: Algorithm::Dwt,
                pattern: "OtterTrace".into(),
                strength: Strength::Robust,
                key: "k123".into(),
            },
        };
        let initial = WatermarkSettings::default();
        let change = write_local_settings(&dir, &initial, &desired).unwrap();
        assert!(write_local_settings(&dir, &initial, &initial).is_err());
        let loaded = crate::desktop::export_job::ExportPreference::load(Some(&dir)).unwrap();
        assert_eq!(loaded.mark, desired);
        let path = dir.join("static-export-policy.json");
        let published = std::fs::read(&path).unwrap();
        std::fs::rename(&path, dir.join("old.json")).unwrap();
        std::fs::write(&path, &published).unwrap();
        assert!(change.rollback().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), published);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
