//! One explicit, version-bound local Loom image task. No Gateway credentials
//! or image URLs enter Otter, and an ambiguous POST is never repeated.
use crate::{
    device_request_cancel::Cancel,
    image_decode::Image,
    loom_local_connection::{http::Local, Error},
    pixels::{self, Pixels},
};
use serde::Serialize;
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
    Polish,
}
impl Route {
    pub(crate) fn limits(&self) -> (&'static str, usize, usize) {
        match self {
            Self::Submit => ("/v1/ai/images/submit", MAX_INPUT / 3 * 4 + 65536, 65536),
            Self::Poll => ("/v1/ai/images/poll", 256, MAX_JSON),
            Self::Cancel => ("/v1/ai/images/cancel", 256, 65536),
            Self::Polish => ("/v1/ai/images/polish", 16 * MIB / 3 * 4 + 65536, 262144),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Edit,
    Mask,
    Reference,
    Extract,
    Layers,
    ExtractAndFill,
}
otter_core::impl_json_enum! {
    for Kind {
        "edit" => Edit,
        "mask" => Mask,
        "reference" => Reference,
        "extract" => Extract,
        "layers" => Layers,
        "extractAndFill" => ExtractAndFill,
    }
}
fn default_all_kinds() -> Vec<Kind> {
    use Kind::*;
    vec![Edit, Mask, Reference, Extract, Layers, ExtractAndFill]
}

#[derive(Clone)]
pub(crate) struct RawInput {
    pub image: Image,
    pub references: Vec<Image>,
    pub mask: Option<Pixels>,
    pub prompt: Zeroizing<String>,
    pub reviewed: bool,
    pub background: Option<String>,
    pub image_size: Option<String>,
    pub aspect_ratio: Option<String>,
}

pub(crate) struct DecodedPlane {
    pub image: Image,
    /// At least one fully clear pixel, not merely an alpha channel.
    pub has_alpha: bool,
    pub opaque: bool,
}
pub(crate) struct RawOutput {
    pub images: Vec<DecodedPlane>,
}
pub(crate) struct PolishRequest {
    pub system_prompt: String,
    pub user_prompt: String,
    pub images: Vec<Image>,
    pub reviewed: bool,
}
pub(crate) struct PolishReply {
    version: u8,
    request_id: String,
    pub model: String,
    pub content: String,
}
otter_core::impl_json_object! {
    for PolishReply (deny_unknown) {
        req "version" => version: u8,
        req "requestId" => request_id: String,
        req "model" => model: String,
        req "content" => content: String,
    }
}
impl PolishReply {
    fn parse(data: &[u8], id: &str, caps: &Capabilities) -> Result<Self> {
        let reply: Self = crate::json_utf8::from_slice(data).map_err(|_| Fault::Invalid)?;
        if reply.version != 1
            || reply.request_id != id
            || reply.content.trim().is_empty()
            || reply.content.contains('\0')
            || reply.model.is_empty()
            || reply.model.len() > 256
            || !reply.model.bytes().all(|b| b.is_ascii_graphic())
            || (!caps.polish_model.is_empty() && reply.model != caps.polish_model)
        {
            return Err(Fault::Invalid);
        }
        Ok(reply)
    }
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

#[derive(PartialEq)]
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
otter_core::impl_json_object! {
    for Limits (allow_unknown) {
        req "maxReferences" => max_references: usize,
        req "maxSide" => max_side: u32,
        req "maxImageBytes" => max_image_bytes: usize,
        req "maxInputBytes" => max_input_bytes: usize,
        req "maxOutputBytes" => max_output_bytes: usize,
        req "maxDecodedBytes" => max_decoded_bytes: usize,
        req "maxPromptBytes" => max_prompt_bytes: usize,
        req "maxLayers" => max_layers: usize,
        req "formats" => formats: Vec<String>,
    }
}
#[derive(PartialEq)]
pub(crate) struct Capabilities {
    version: u8,
    config_id: String,
    channel: String,
    base_url: Option<String>,
    pub model: String,
    authorized: bool,
    configured: bool,
    pub polish_model: String,
    pub operations: Vec<Kind>,
    verification: String,
    timeout_seconds: u64,
    limits: Limits,
}
otter_core::impl_json_object! {
    for Capabilities (allow_unknown) {
        req "version" => version: u8,
        req "configId" => config_id: String,
        req "channel" => channel: String,
        def "baseUrl" => base_url: Option<String>,
        req "model" => model: String,
        req "authorized" => authorized: bool,
        req "configured" => configured: bool,
        def "polishModel" => polish_model: String,
        def "operations" => operations: Vec<Kind> [default default_all_kinds()],
        req "verification" => verification: String,
        req "timeoutSeconds" => timeout_seconds: u64,
        req "limits" => limits: Limits,
    }
}
impl Capabilities {
    pub(crate) fn gateway(&self) -> &str {
        self.base_url.as_deref().unwrap_or(&self.channel)
    }
    pub(crate) fn max_refs(&self) -> usize {
        self.limits.max_references.min(MAX_REFS)
    }
    pub(crate) fn admit_output(&self, image: &Image, count: usize) -> Result<()> {
        if count > self.limits.max_layers
            || image.pixels.len().saturating_mul(count) > self.limits.max_decoded_bytes
        {
            return Err(Fault::Limit);
        }
        admit_output(image, count)
    }
    fn validate(&self) -> Result<()> {
        if !self.authorized || !self.configured {
            return Err(Fault::Denied);
        }
        let valid =
            |s: &str| !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic());
        let url = url::Url::parse(self.gateway()).map_err(|_| Fault::Invalid)?;
        let has_duplicate_ops = self
            .operations
            .iter()
            .enumerate()
            .any(|(i, op)| self.operations[..i].contains(op));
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
            || (!self.polish_model.is_empty() && !valid(&self.polish_model))
            || !self.limits.formats.iter().any(|format| format == "png")
            || self.verification != "unverified"
            || self.operations.len() > 6
            || has_duplicate_ops
            || self.limits.max_side == 0
            || self.limits.max_image_bytes == 0
            || self.limits.max_input_bytes == 0
            || self.limits.max_output_bytes == 0
            || self.limits.max_decoded_bytes == 0
            || self.limits.max_prompt_bytes == 0
            || self.limits.max_layers == 0
            || !(1..=900).contains(&self.timeout_seconds)
        {
            return Err(Fault::Invalid);
        }
        Ok(())
    }
}

// Peak decode includes the poll envelope, compressed bytes and decoder scratch.
pub(crate) fn admit_output(image: &Image, count: usize) -> Result<()> {
    let estimate = image.pixels.len().saturating_mul(count);
    if estimate > 256 * MIB {
        return Err(Fault::Limit);
    }
    let _admission =
        pixels::reserve(estimate + MAX_JSON + MAX_OUTPUT + 8 * MIB).ok_or(Fault::Limit)?;
    Ok(())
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
        let loom_id = local.loom_identity(cancel)?;
        Ok((local, loom_id))
    }

    pub(crate) fn discover(cancel: &Cancel) -> Result<Self> {
        let (local, loom_id) = Self::local(cancel)?;
        let caps: Capabilities = local.request_typed("/v1/ai/images/capabilities", None, cancel)?;
        caps.validate()?;
        Ok(Self {
            local,
            loom_id,
            caps,
        })
    }

    /// Spatial editing is bound to the selected, connected Loom. Never fall
    /// through to a different local daemon when the selected one is remote.
    pub(crate) fn discover_for(loom_id: &str, cancel: &Cancel) -> Result<Self> {
        let target = Self::discover(cancel)?;
        if target.loom_id != loom_id {
            return Err(Fault::Changed);
        }
        if target.caps.operations.is_empty() {
            return Err(Fault::Denied);
        }
        Ok(target)
    }

    #[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
    pub(crate) fn execute(
        &self,
        input: Input,
        cancel: &Cancel,
        recheck: impl FnOnce() -> bool,
    ) -> Result<Candidate> {
        input.check_kind(&self.caps)?;
        crate::ai_flow_verify::legacy(input, cancel, |raw| self.execute_raw(raw, cancel, recheck))
    }

    fn authorize(&self, cancel: &Cancel, recheck: impl FnOnce() -> bool) -> Result<()> {
        let fresh = Self::discover(cancel)?;
        if !self.local.same_authority(&fresh.local)
            || self.loom_id != fresh.loom_id
            || self.caps != fresh.caps
            || !recheck()
        {
            return Err(Fault::Changed);
        }
        if cancel.is_stopped() {
            return Err(Fault::Stopped);
        }
        Ok(())
    }

    pub(crate) fn polish(
        &self,
        input: PolishRequest,
        cancel: &Cancel,
        recheck: impl FnOnce() -> bool,
    ) -> Result<PolishReply> {
        let id = encode::request_id()?;
        let wire = input.encode(&self.caps, &id, cancel)?;
        self.authorize(cancel, recheck)?;
        let _lease = pixels::reserve(Route::Polish.limits().2).ok_or(Fault::Limit)?;
        let reply = self.local.image_task(Route::Polish, &wire.bytes, cancel)?;
        PolishReply::parse(&reply, &id, &self.caps)
    }

    pub(crate) fn execute_raw(
        &self,
        input: RawInput,
        cancel: &Cancel,
        recheck: impl FnOnce() -> bool,
    ) -> Result<RawOutput> {
        let request_id = encode::request_id()?;
        let wire = input.encode(&self.caps, &request_id, cancel)?;
        self.authorize(cancel, recheck)?;
        let query = otter_core::json_vec_obj! {
            "version" => 1u32,
            "requestId" => request_id.as_str(),
        }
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

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[derive(Clone)]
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
