//! The synchronously upgraded native product requests only current v3; no discovery negotiation, legacy-route probes, or failure replay.
use super::*;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::live_relay_http::art_prepare) struct PrepareBody<'a> {
    pub binding: &'a wire::Binding,
    pub permissions: &'a [wire::Permission],
    pub services: &'a [String],
    pub known_source_digest: &'a str,
}

fn encode_body(request: &PrepareBody<'_>) -> Result<Vec<u8>, Error> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct WireBody<'a> {
        protocol_version: &'static str,
        binding: &'a wire::Binding,
        permissions: &'a [wire::Permission],
        services: &'a [String],
        known_source_digest: &'a str,
    }
    let body = crate::json_utf8::to_vec(&WireBody {
        protocol_version: grant::package::visibility::PREPARE,
        binding: request.binding,
        permissions: request.permissions,
        services: request.services,
        known_source_digest: request.known_source_digest,
    })
    .map_err(|_| Error::Input)?;
    if body.len() > 16 * 1024 {
        return Err(Error::Limit);
    }
    Ok(body)
}

pub(in crate::live_relay_http::art_prepare) fn fetch(
    client: &Client,
    lease: &Lease,
    request: &PrepareBody<'_>,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    let body = encode_body(request)?;
    lease
        .control(client)
        .map_err(|_| Error::Lease)?
        .send_limited(
            "POST",
            grant::package::visibility::ROUTE,
            &body,
            Duration::from_secs(10),
            MAX_RESPONSE + wire::MAX_ENVELOPE,
        )
        .map_err(Error::Http)
}

pub(in crate::live_relay_http::art_prepare) fn renew(
    client: &Client,
    lease: &Lease,
    request: &PrepareBody<'_>,
    deadline: std::time::Instant,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    let body = encode_body(request)?;
    lease
        .execution_control(client)
        .map_err(|_| Error::Lease)?
        .send_until(
            "POST",
            grant::package::visibility::ROUTE,
            &body,
            deadline.min(std::time::Instant::now() + Duration::from_secs(10)),
            2 * wire::MAX_ENVELOPE + 1024,
        )
        .map_err(Error::Http)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "art_prepare_package_discovery_tests.rs"]
mod tests;
