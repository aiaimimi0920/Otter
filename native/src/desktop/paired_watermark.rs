//! Strict visible-watermark wire contract. The invisible layer is local and is not reported.
pub(crate) mod profile;

use super::export::watermark::Settings;
use serde::{Deserialize, Serialize};

pub(crate) const PROTOCOL: &str = "neuro.otter.watermark.v1";
pub(crate) const MAX_JSON: usize = 8 * 1024;
pub(crate) const TTL: u64 = 15_000;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mark {
    enabled: bool,
    pattern: String,
    position: u8,
    angle: i16,
    step: [u32; 2],
    size: u8,
    rgb: u32,
    opacity: u8,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Intent {
    pub request_id: String,
    receiver_generation: String,
    pub expected_revision: String,
    pub valid_for_ms: u64,
    pub mark: Mark,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Delivery {
    protocol: String,
    loom_id: String,
    device_id: String,
    pub receiver_generation: String,
    pub request: Option<Intent>,
}

impl Delivery {
    pub(crate) fn parse(
        bytes: &[u8],
        loom: &str,
        device: &str,
        generation: Option<&str>,
    ) -> Option<Self> {
        use crate::loom_locale_protocol::identifier;
        let value: Self = serde_json::from_slice(bytes).ok()?;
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
