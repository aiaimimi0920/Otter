//! One explicit visual push. JSON contains a single flat PNG and no source attachments.
use base64::{display::Base64Display, engine::general_purpose::STANDARD};
use otter_core::mcp_context_policy::{
    clean_note, digest_matches, make_handle, ContextLeaseTtl, MAX_OCR, MAX_PNG, MAX_RECEIPT,
    MAX_REQUEST, PROTOCOL,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::time::UNIX_EPOCH;
use zeroize::Zeroizing;

pub(crate) fn digest(png: &[u8]) -> String {
    format!("{:x}", Sha256::digest(png))
}

pub(crate) fn now() -> Option<u64> {
    UNIX_EPOCH.elapsed().ok()?.as_millis().try_into().ok()
}

pub(crate) struct Push {
    pub png: crate::pixels::Pixels,
    pub digest: String,
    pub dimensions: [u32; 2],
    pub lease: ContextLeaseTtl,
    pub note: Zeroizing<String>,
    pub ocr: Option<Zeroizing<String>>,
}

struct EncodedPng<'a>(&'a [u8]);
impl Serialize for EncodedPng<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&Base64Display::new(self.0, &STANDARD))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    protocol: &'static str,
    request_id: &'a str,
    png_sha256: &'a str,
    width: u32,
    height: u32,
    ttl_seconds: u32,
    burn_on_first_read: bool,
    intent_note: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    ocr_text: Option<&'a str>,
    png_base64: EncodedPng<'a>,
}

pub(crate) struct Wire {
    pub body: Zeroizing<Vec<u8>>,
    _budget: crate::byte_budget::Lease,
}

impl Push {
    pub(crate) fn encode(&self, id: &str) -> Option<Wire> {
        let [width, height] = self.dimensions;
        crate::viewport::checked_image_bytes(width, height)?;
        let valid_ocr = self.ocr.as_ref().is_none_or(|s| {
            !s.trim().is_empty()
                && s.len() <= MAX_OCR
                && !s.chars().any(|c| {
                    (c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
                        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        });
        if self.png.is_empty()
            || self.png.len() > MAX_PNG
            || !valid_ocr
            || !digest_matches(&self.digest, &self.digest)
        {
            return None;
        }
        let note = Zeroizing::new(clean_note(&self.note));
        let (ttl_seconds, burn_on_first_read) = self.lease.parameters();
        let capacity = self.png.len().div_ceil(3) * 4
            + 1024
            + 6 * (note.len() + self.ocr.as_ref().map_or(0, |s| s.len()));
        let mut budget = crate::pixels::reserve(capacity)?;
        let mut body = Zeroizing::new(Vec::new());
        body.try_reserve_exact(capacity).ok()?;
        if !budget.grow_to(body.capacity()) {
            return None;
        }
        serde_json::to_writer(
            &mut *body,
            &Request {
                protocol: PROTOCOL,
                request_id: id,
                png_sha256: &self.digest,
                width,
                height,
                ttl_seconds,
                burn_on_first_read,
                intent_note: &note,
                ocr_text: self.ocr.as_ref().map(|s| s.as_str()),
                png_base64: EncodedPng(&self.png),
            },
        )
        .ok()?;
        (body.len() <= MAX_REQUEST).then_some(Wire {
            body,
            _budget: budget,
        })
    }
}

struct Receipt {
    protocol: String,
    loom_id: String,
    context_id: String,
    mcp_handle: String,
    png_sha256: String,
    expires_at_ms: u64,
}
otter_core::impl_json_object! {
    for Receipt (deny_unknown) {
        req "protocol" => protocol: String,
        req "loomId" => loom_id: String,
        req "contextId" => context_id: String,
        req "mcpHandle" => mcp_handle: String,
        req "pngSha256" => png_sha256: String,
        req "expiresAtMs" => expires_at_ms: u64,
    }
}

pub(crate) fn receipt(
    data: &[u8],
    loom: &str,
    sha: &str,
    lease: ContextLeaseTtl,
    now: u64,
) -> Option<String> {
    if data.len() > MAX_RECEIPT {
        return None;
    }
    let r = crate::json_utf8::from_slice::<Receipt>(data).ok()?;
    let handle = make_handle(&r.context_id)?;
    let window = u64::from(lease.parameters().0) * 1000;
    // Ten seconds of clock tolerance is sufficient for the established transport budget.
    (r.protocol == PROTOCOL
        && r.loom_id == loom
        && r.mcp_handle == handle
        && digest_matches(sha, &r.png_sha256)
        && r.expires_at_ms > now
        && r.expires_at_ms <= now.saturating_add(window + 10_000))
    .then_some(handle)
}

pub(crate) fn request_id() -> windows::core::Result<String> {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid()? };
    let t = id.data4;
    Ok(format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        id.data1, id.data2, id.data3, t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7]
    ))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_mcp_context_protocol_tests.rs"]
mod tests;
