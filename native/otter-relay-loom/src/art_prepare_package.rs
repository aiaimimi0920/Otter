//! Controlled resource downloads for explicit package preparation; serial in the original worker, rechecking original Permit/Lease and shared deadline before/after each resource.
use super::*;
use crate::{
    art_execution_grant::package::{Resource, RESOURCE},
    art_package_content::Asset,
    art_source_cache::Store,
};
#[path = "art_prepare_package_request.rs"]
pub(super) mod request;
pub(super) struct Response {
    pub protocol_version: String,
    pub grant: wire::Envelope,
    pub source: serde_json::Value,
    pub package: wire::Envelope,
}
otter_core::impl_json_object! {
    for Response (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "grant" => grant: wire::Envelope,
        req "source" => source: serde_json::Value,
        req "package" => package: wire::Envelope,
    }
}
struct Reply {
    protocol_version: String,
    grant_id: String,
    resource_id: String,
    digest: String,
    bytes: String,
}
otter_core::impl_json_object! {
    for Reply (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "grantId" => grant_id: String,
        req "resourceId" => resource_id: String,
        req "digest" => digest: String,
        req "bytes" => bytes: String,
    }
}
fn current(prepared: &Prepared) -> Result<(), Error> {
    let time = now().map_err(Error::Http)?;
    prepared
        .lease
        .validate(&prepared.request.binding.origin, time)
        .map_err(|_| Error::Lease)?;
    prepared
        .permit
        .lock()
        .map_err(|_| Error::Lease)?
        .authorize(
            &prepared.request.binding,
            time,
            true,
            prepared.lease.execution_stopped(),
        )
        .map_err(Error::Grant)?;
    Ok(())
}
pub(super) fn accept(
    prepared: &mut Prepared,
    envelope: &wire::Envelope,
    cache: &Store,
    device_key: &str,
) -> Result<bool, Error> {
    let bytes = crate::json_utf8::to_vec(envelope).map_err(|_| Error::Wire)?;
    let proof = grant::package::visibility::Package::verify(&bytes, prepared.pin.issuer())
        .map_err(Error::Grant)?;
    let package = proof.package;
    let original: wire::Envelope =
        crate::json_utf8::from_slice(&prepared.envelope).map_err(|_| Error::Wire)?;
    let original: wire::Grant =
        crate::json_utf8::from_slice(&STANDARD.decode(original.payload).map_err(|_| Error::Wire)?)
            .map_err(|_| Error::Wire)?;
    if package.grant != original
        || (!package.device_public_key.is_empty() && package.device_public_key != device_key)
    {
        return Err(Error::Input);
    }
    let key = cache::key(&prepared.request, &prepared.pin);
    let deadline = prepared
        .deadline(true)
        .1
        .min(std::time::Instant::now() + Duration::from_secs(10));
    for resource in package.resources {
        current(prepared)?;
        let bytes = match crate::art_package_cache::load(cache, &key, &resource)
            .ok()
            .flatten()
        {
            Some(bytes) => bytes,
            None => fetch(prepared, &original.grant_id, &resource, deadline)?,
        };
        let asset = Asset::accept(resource, bytes).map_err(|_| Error::Wire)?;
        current(prepared)?;
        prepared.assets.push(asset);
    }
    crate::art_package_content::merge(
        signed::runtime::Content::empty(otter_core::json_obj_lit! {
            "state" => otter_core::json_obj_lit! {},
        }),
        &prepared.assets,
    )
    .map_err(|_| Error::Limit)?;
    current(prepared)?;
    prepared.ports = Some(proof.ports);
    prepared.visibility = Some(proof.visibility);
    Ok(!package.device_public_key.is_empty())
}
fn fetch(
    prepared: &Prepared,
    grant_id: &str,
    resource: &Resource,
    deadline: std::time::Instant,
) -> Result<Vec<u8>, Error> {
    let envelope: wire::Envelope =
        crate::json_utf8::from_slice(&prepared.envelope).map_err(|_| Error::Wire)?;
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ResourceBody<'a> {
        protocol_version: &'static str,
        grant: &'a wire::Envelope,
        resource_id: &'a str,
    }
    let body = crate::json_utf8::to_vec(&ResourceBody {
        protocol_version: RESOURCE,
        grant: &envelope,
        resource_id: &resource.id,
    })
    .map_err(|_| Error::Wire)?;
    if body.len() > 32 * 1024 {
        return Err(Error::Limit);
    }
    let client = prepared.client.as_ref().ok_or(Error::Input)?;
    let response = prepared
        .lease
        .control(client)
        .map_err(|_| Error::Lease)?
        .send_until(
            "POST",
            "/v1/art/local/resource",
            &body,
            deadline,
            4 * (resource.size as usize).div_ceil(3) + 1024,
        )
        .map_err(Error::Http)?;
    let reply: Reply = crate::json_utf8::from_slice(&response).map_err(|_| Error::Wire)?;
    if reply.protocol_version != RESOURCE
        || reply.grant_id != grant_id
        || reply.resource_id != resource.id
        || reply.digest != resource.digest
        || reply.bytes.len() > 4 * (resource.size as usize).div_ceil(3)
    {
        return Err(Error::Wire);
    }
    STANDARD.decode(reply.bytes).map_err(|_| Error::Wire)
}
