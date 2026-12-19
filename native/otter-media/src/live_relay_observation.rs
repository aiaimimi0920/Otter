//! Remote semantic-observation contract; independent of UIA/windows, with authentication and session/epoch checked by the outer control owner.
use crate::live_relay_viewer_identity::{identifier, parse, MAX_JSON};
use serde::Serialize;

pub const MAX_OBSERVATIONS: usize = 256;
const MAX_VALUE: usize = 64 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Json,
    Invalid,
    Limit,
    Sequence,
    Duplicate,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Unknown,
    Detected,
    Observing,
    Stable,
    Triggered,
    Stale,
    Error,
}
otter_core::impl_json_enum! {
    for State {
        "unknown" => Unknown,
        "detected" => Detected,
        "observing" => Observing,
        "stable" => Stable,
        "triggered" => Triggered,
        "stale" => Stale,
        "error" => Error,
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    UiAutomation,
    AppAdapter,
    Vision,
    Unknown,
}
otter_core::impl_json_enum! {
    for Source {
        "ui_automation" => UiAutomation,
        "app_adapter" => AppAdapter,
        "vision" => Vision,
        "unknown" => Unknown,
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Exact,
    High,
    Medium,
    Low,
}
otter_core::impl_json_enum! {
    for Confidence {
        "exact" => Exact,
        "high" => High,
        "medium" => Medium,
        "low" => Low,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Locator {
    pub automation_id: Option<String>,
    pub name: Option<String>,
    pub control_type: String,
    pub ancestor_path: Vec<String>,
    pub runtime_id: Option<Vec<i32>>,
}
otter_core::impl_json_object! {
    for Locator (deny_unknown) {
        def "automationId" => automation_id: Option<String>,
        def "name" => name: Option<String>,
        req "controlType" => control_type: String,
        req "ancestorPath" => ancestor_path: Vec<String>,
        def "runtimeId" => runtime_id: Option<Vec<i32>>,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub observation_id: String,
    pub sequence: u64,
    pub state: State,
    pub source: Source,
    pub confidence: Confidence,
    pub observed_at_ms: u64,
    pub stable_since_ms: Option<u64>,
    pub locator: Option<Locator>,
    pub value: Option<serde_json::Value>,
    pub reason: Option<String>,
}
otter_core::impl_json_object! {
    for Observation (deny_unknown) {
        req "observationId" => observation_id: String,
        req "sequence" => sequence: u64,
        req "state" => state: State,
        req "source" => source: Source,
        req "confidence" => confidence: Confidence,
        req "observedAtMs" => observed_at_ms: u64,
        def "stableSinceMs" => stable_since_ms: Option<u64>,
        def "locator" => locator: Option<Locator>,
        def "value" => value: Option<serde_json::Value>,
        def "reason" => reason: Option<String>,
    }
}
fn text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.chars().count() <= max
}
impl Observation {
    #[inline(never)]
    pub fn from_json_str(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > MAX_JSON {
            return Err(Error::Json);
        }
        let text = otter_core::json_utf8::validate_utf8(bytes).map_err(|_| Error::Json)?;
        let value = Self::from_json_str(text).map_err(|_| Error::Json)?;
        value.validate()?;
        Ok(value)
    }
    pub fn validate(&self) -> Result<(), Error> {
        if !identifier(&self.observation_id)
            || self.sequence == 0
            || self.observed_at_ms == 0
            || self
                .stable_since_ms
                .is_some_and(|at| at > self.observed_at_ms)
            || (matches!(self.state, State::Unknown | State::Stale | State::Error)
                && self.value.is_some())
            || (self.source == Source::Unknown && self.confidence != Confidence::Low)
            || (self.source == Source::Vision && self.confidence == Confidence::Exact)
            || (self.source == Source::UiAutomation && self.locator.is_none())
            || self.reason.as_ref().is_some_and(|v| !text(v, 512))
        {
            return Err(Error::Invalid);
        }
        if let Some(locator) = &self.locator {
            if !text(&locator.control_type, 160)
                || locator
                    .automation_id
                    .as_ref()
                    .is_some_and(|v| !text(v, 512))
                || locator.name.as_ref().is_some_and(|v| !text(v, 512))
                || locator.ancestor_path.len() > 64
                || locator.ancestor_path.iter().any(|v| !text(v, 512))
                || locator.runtime_id.as_ref().is_some_and(|v| v.len() > 64)
            {
                return Err(Error::Invalid);
            }
        }
        if let Some(value) = &self.value {
            if otter_core::json_utf8::to_vec(value)
                .map_err(|_| Error::Json)?
                .len()
                > MAX_VALUE
            {
                return Err(Error::Limit);
            }
        }
        Ok(())
    }
}

#[path = "live_relay_observation_store.rs"]
pub mod store;
pub use store::Observations;
#[path = "live_relay_observation_summary.rs"]
pub mod summary;
pub use summary::{Capabilities, Capability, Summary};
#[cfg(test)]
#[path = "live_relay_observation_tests.rs"]
mod tests;
