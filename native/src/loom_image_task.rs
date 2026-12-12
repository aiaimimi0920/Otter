//! One explicit, version-bound local Loom image task. No Gateway credentials
//! or image URLs enter Otter, and an ambiguous POST is never repeated.
use crate::{
    device_request_cancel::Cancel,
    image_decode::Image,
    loom_local_connection::{http::Local, Error},
    pixels::{self, Pixels},
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

#[path = "loom_image_encode.rs"]
mod encode;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_image_probe.rs"]
mod probe;
#[path = "loom_image_result.rs"]
mod result;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_image_tests.rs"]
mod tests;

const MIB: usize = 1024 * 1024;
const MAX_PNG: usize = 12 * MIB;
const MAX_INPUT: usize = 24 * MIB;
const MAX_OUTPUT: usize = 32 * MIB;
const MAX_JSON: usize = MAX_OUTPUT.div_ceil(3) * 4 + 65536;
pub(crate) const MAX_SIDE: u32 = 4096;
pub(crate) const MAX_REFS: usize = 4;

pub(crate) enum Route {
    Submit,
    Poll,
    Cancel,
}
impl Route {
    pub(crate) fn limits(&self) -> (&'static str, usize, usize) {
        match self {
            Self::Submit => ("/v1/ai/images/submit", MAX_INPUT / 3 * 4 + 65536, 65536),
            Self::Poll => ("/v1/ai/images/poll", 256, MAX_JSON),
            Self::Cancel => ("/v1/ai/images/cancel", 256, 65536),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Edit,
    Mask,
    Reference,
    Extract,
    Layers,
    ExtractAndFill,
}
pub(crate) struct Candidate {
    pub size: (u32, u32),
    pub kind: Kind,
    pub images: Vec<Pixels>,
    pub new_pin: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Fault {
    Offline,
    Denied,
    Changed,
    Invalid,
    Limit,
    Unknown,
    Stopped,
    Failed,
    Timeout,
}
type Result<T> = std::result::Result<T, Fault>;
impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        match e {
            Error::DeviceDenied => Self::Denied,
            Error::Stopped => Self::Stopped,
            Error::Response => Self::Invalid,
            _ => Self::Offline,
        }
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Limits {
    max_references: usize,
    max_side: u32,
    max_image_bytes: usize,
    max_input_bytes: usize,
    max_output_bytes: usize,
    max_decoded_bytes: usize,
    max_prompt_bytes: usize,
    max_layers: usize,
    formats: Vec<String>,
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Capabilities {
    version: u8,
    config_id: String,
    channel: String,
    base_url: Option<String>,
    pub model: String,
    authorized: bool,
    configured: bool,
    pub operations: Vec<Kind>,
    verification: String,
    timeout_seconds: u64,
    limits: Limits,
}
impl Capabilities {
    pub(crate) fn gateway(&self) -> &str {
        self.base_url.as_deref().unwrap_or(&self.channel)
    }
    pub(crate) fn max_refs(&self) -> usize {
        self.limits.max_references.min(MAX_REFS)
    }
    fn validate(&self) -> Result<()> {
        if !self.authorized || !self.configured || self.operations.is_empty() {
            return Err(Fault::Denied);
        }
        let valid =
            |s: &str| !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic());
        let url = url::Url::parse(self.gateway()).map_err(|_| Fault::Invalid)?;
        if self.version != 1
            || !matches!(self.channel.as_str(), "gateway1" | "gateway2")
            || !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !valid(self.gateway())
            || self.config_id.len() != 64
            || !self.config_id.bytes().all(|b| b.is_ascii_hexdigit())
            || !valid(&self.model)
            || !self.limits.formats.iter().any(|format| format == "png")
            || self.verification != "unverified"
            || self.operations.len() > 6
            || !(1..=900).contains(&self.timeout_seconds)
        {
            return Err(Fault::Invalid);
        }
        Ok(())
    }
}

pub(crate) struct Target {
    local: Local,
    loom_id: String,
    pub caps: Capabilities,
}
impl Target {
    fn local(cancel: &Cancel) -> Result<(Local, String)> {
        // A missing explicitly selected manifest must not silently redirect an
        // image submission to an unrelated desktop daemon.
        let pinned = std::env::var_os("LOOM_MANIFEST_PATH")
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from);
        let local = Local::new(
            crate::loom_discovery::Config::from_env()
                .load_media_with(|path| {
                    if pinned.as_ref().is_some_and(|p| p != path) {
                        return Err(std::io::ErrorKind::PermissionDenied.into());
                    }
                    std::fs::File::open(path)
                })
                .map_err(|_| Fault::Offline)?,
        )?;
        let identity = local.request("/v1/otter/identity", None, cancel)?;
        let loom_id = identity["loomId"]
            .as_str()
            .filter(|s| crate::projection_delivery::share::loom_id(s))
            .filter(|_| identity["protocolVersion"] == "loom.connection.v1")
            .ok_or(Fault::Invalid)?
            .to_owned();
        Ok((local, loom_id))
    }

    pub(crate) fn discover(cancel: &Cancel) -> Result<Self> {
        let (local, loom_id) = Self::local(cancel)?;
        let caps: Capabilities =
            serde_json::from_value(local.request("/v1/ai/images/capabilities", None, cancel)?)
                .map_err(|_| Fault::Invalid)?;
        caps.validate()?;
        Ok(Self {
            local,
            loom_id,
            caps,
        })
    }

    pub(crate) fn execute(
        &self,
        input: Input,
        cancel: &Cancel,
        recheck: impl FnOnce() -> bool,
    ) -> Result<Candidate> {
        let request_id = encode::request_id()?;
        let wire = input.encode(&self.caps, &request_id, cancel)?;
        let fresh = Self::discover(cancel)?;
        if !self.local.same_authority(&fresh.local)
            || self.loom_id != fresh.loom_id
            || self.caps != fresh.caps
            || !recheck()
        {
            return Err(Fault::Changed);
        }
        let query = serde_json::to_vec(&serde_json::json!({"version":1,"requestId":request_id}))
            .map_err(|_| Fault::Invalid)?;
        let deadline = Instant::now() + Duration::from_secs(self.caps.timeout_seconds + 10);
        let first = self.local.image_task(Route::Submit, &wire.bytes, cancel);
        drop(wire);
        let result = poll(
            first,
            &request_id,
            deadline,
            cancel,
            |route, stop| self.local.image_task(route, &query, stop),
            |payload| result::decode(&input, &self.caps, payload, cancel),
        );
        if matches!(result, Err(Fault::Stopped | Fault::Timeout)) || cancel.is_stopped() {
            // A cancellation request is best effort, not proof of provider cancellation.
            let _ = self.local.image_task(Route::Cancel, &query, &Cancel::new());
            if cancel.is_stopped() {
                return Err(Fault::Stopped);
            }
        }
        result
    }
}

pub(crate) struct Input {
    pub image: Image,
    pub references: Vec<Image>,
    pub mask: Option<Pixels>,
    pub prompt: Zeroizing<String>,
    pub kind: Kind,
    pub reviewed: bool,
}
type Reply = Result<Zeroizing<Vec<u8>>>;

fn poll<T>(
    first: Reply,
    id: &str,
    deadline: Instant,
    cancel: &Cancel,
    mut query: impl FnMut(Route, &Cancel) -> Reply,
    decode: impl FnOnce(result::Output<'_>) -> Result<T>,
) -> Result<T> {
    let mut next = Some(first);
    let mut misses = 0;
    loop {
        if cancel.is_stopped() {
            return Err(Fault::Stopped);
        }
        if Instant::now() >= deadline {
            return Err(Fault::Timeout);
        }
        let mut budget =
            pixels::reserve(if next.is_some() { 65536 } else { MAX_JSON }).ok_or(Fault::Limit)?;
        match next.take().unwrap_or_else(|| query(Route::Poll, cancel)) {
            Ok(bytes) => {
                if !budget.grow_to(bytes.capacity()) {
                    return Err(Fault::Limit);
                }
                if cancel.is_stopped() {
                    return Err(Fault::Stopped);
                }
                if Instant::now() >= deadline {
                    return Err(Fault::Timeout);
                }
                misses = 0;
                if let Some(output) = result::parse(&bytes, id)? {
                    return decode(output);
                }
            }
            Err(Fault::Offline) => {
                misses += 1;
                if misses >= 4 {
                    return Err(Fault::Unknown);
                }
            }
            Err(e) => return Err(e),
        }
        drop(budget);
        cancel.wait(Duration::from_millis(650));
    }
}
