//! An authenticated device fetches the exact approved package description; this is not execution permission, and prepare still independently verifies signatures and permissions.
//! origin/device come only from the original Client/Lease; the host supplies workspace/instance, and responses cannot override those identities.
use super::{now, Client, Control};
use crate::{
    art_execution_grant::{self as grant, wire, Expected},
    device_authorization_lease::Lease,
    live_relay_http::art_prepare::Request,
};
use std::{sync::Arc, time::Duration};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Wire,
    Lease,
    Http(super::Error),
    Contract(grant::Error),
}
struct Response {
    protocol_version: String,
    descriptor: Package,
}
otter_core::impl_json_object! {
    for Response (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "descriptor" => descriptor: Package,
    }
}
struct Package {
    art_id: String,
    art_version: String,
    package_digest: String,
    sdk_version: String,
    permissions: Vec<wire::Permission>,
    services: Vec<String>,
}
otter_core::impl_json_object! {
    for Package (deny_unknown) {
        req "artId" => art_id: String,
        req "artVersion" => art_version: String,
        req "packageDigest" => package_digest: String,
        req "sdkVersion" => sdk_version: String,
        req "permissions" => permissions: Vec<wire::Permission>,
        req "services" => services: Vec<String>,
    }
}
pub struct Descriptor {
    package: Package,
    origin: String,
    lease: Arc<Lease>,
}
impl Descriptor {
    /// Call serially in the background; do not overlap other network operations on the same Lease.
    pub fn fetch(client: &Client, lease: Arc<Lease>, art: &str) -> Result<Self, Error> {
        if art.is_empty() || art.len() > 257 {
            return Err(Error::Input);
        }
        lease
            .validate(client.origin(), now().map_err(Error::Http)?)
            .map_err(|_| Error::Lease)?;
        let body = otter_core::json_vec_obj! {
            "artId" => art,
        }
        .map_err(|_| Error::Input)?;
        let bytes = lease
            .control(client)
            .map_err(|_| Error::Lease)?
            .art_description(&body)?;
        let value = Self::accept(&bytes, art, client.origin(), lease)?;
        value.validate_lease()?;
        Ok(value)
    }
    fn accept(bytes: &[u8], art: &str, origin: &str, lease: Arc<Lease>) -> Result<Self, Error> {
        if bytes.len() > 16 * 1024 {
            return Err(Error::Wire);
        }
        let response: Response = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Wire)?;
        if response.protocol_version != "loom.art.local.describe.v1"
            || response.descriptor.art_id != art
        {
            return Err(Error::Input);
        }
        let value = Self {
            package: response.descriptor,
            origin: origin.into(),
            lease,
        };
        // Validate package and scope first; temporary identities only validate structure and are never sent or used to create a Registry/Permit.
        value.make_request("validation", "validation", 1)?;
        Ok(value)
    }
    fn validate_lease(&self) -> Result<(), Error> {
        self.lease
            .validate(&self.origin, now().map_err(Error::Http)?)
            .map_err(|_| Error::Lease)
    }
    fn make_request(
        &self,
        workspace: &str,
        instance: &str,
        generation: u64,
    ) -> Result<Request, Error> {
        let p = &self.package;
        let request = Request {
            binding: wire::Binding {
                origin: self.origin.clone(),
                device_id: self.lease.device_id().into(),
                workspace_id: workspace.into(),
                instance_id: instance.into(),
                generation,
                request_id: "pending".into(), // The Registry generates a fresh ID at the actual begin.
                art_id: p.art_id.clone(),
                art_version: p.art_version.clone(),
                package_digest: p.package_digest.clone(),
                sdk_version: p.sdk_version.clone(),
            },
            permissions: p.permissions.clone(),
            services: p.services.clone(),
        };
        grant::validate_expected(&Expected {
            binding: &request.binding,
            permissions: &request.permissions,
            services: &request.services,
        })
        .map_err(Error::Contract)?;
        Ok(request)
    }
    /// Consume the description and transfer the original lease; approval may have changed, so never mount directly from it or bypass prepare.
    pub fn into_request(
        self,
        workspace: &str,
        instance: &str,
        generation: u64,
    ) -> Result<(Request, Arc<Lease>), Error> {
        self.validate_lease()?;
        let request = self.make_request(workspace, instance, generation)?;
        Ok((request, self.lease))
    }
}
impl Control<'_> {
    fn art_description(&self, body: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
        self.send_limited(
            "POST",
            "/v1/art/local/describe",
            body,
            Duration::from_secs(10),
            16 * 1024,
        )
        .map_err(Error::Http)
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "art_describe_tests.rs"]
mod tests;
