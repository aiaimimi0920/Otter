//! The synchronously upgraded native product requests only current v3; no discovery negotiation, legacy-route probes, or failure replay.
use super::*;
fn encode(mut request: serde_json::Value) -> Result<Vec<u8>, Error> {
    request["protocolVersion"] = grant::package::visibility::PREPARE.into();
    let body = serde_json::to_vec(&request).map_err(|_| Error::Input)?;
    if body.len() > 16 * 1024 {
        return Err(Error::Limit);
    }
    Ok(body)
}
pub(in crate::live_relay_http::art_prepare) fn fetch(
    client: &Client,
    lease: &Lease,
    request: serde_json::Value,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    let body = encode(request)?;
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
    request: serde_json::Value,
    deadline: std::time::Instant,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    let body = encode(request)?;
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
