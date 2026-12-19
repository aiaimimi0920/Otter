//! Same-session reauthorization over the original v3 admission route. Only
//! verified read-only action panels are eligible; no caching or remounting.
use super::*;
use crate::art_execution_grant::package::{
    ports::Ports,
    visibility::{self, Visibility},
    Resource,
};
use std::time::Instant;

// Renew between operations, before starting another operation with the normal
// 60s total service budget. An already running operation never changes grant.
pub(crate) const LEAD: Duration = Duration::from_secs(75);

pub(crate) struct Renewal {
    request: Request,
    pin: Pin,
    client: Client,
    ports: Ports,
    visibility: Visibility,
    resources: Vec<Resource>,
    attempted_expiry: Option<u64>,
}

impl Prepared {
    pub(crate) fn online_renewal(&self) -> Option<Renewal> {
        if self.resumed
            || self.request.services.is_empty()
            || !self.request.services.iter().all(|service| {
                service
                    .strip_prefix("art-action:")
                    .is_some_and(|action| !action.is_empty())
            })
        {
            return None;
        }
        self.permit.lock().ok()?.online_source_digest()?;
        Some(Renewal {
            request: self.request.clone(),
            pin: self.pin.clone(),
            client: self.client.as_ref()?.clone(),
            ports: self.ports.as_ref()?.clone(),
            visibility: self.visibility.as_ref()?.clone(),
            resources: self
                .assets
                .iter()
                .map(|asset| asset.resource.clone())
                .collect(),
            attempted_expiry: None,
        })
    }
}

impl Renewal {
    pub(crate) fn eligible(&self, expires: u64, lease: &Lease) -> bool {
        expires < lease.expires_at_ms() && self.attempted_expiry != Some(expires)
    }

    pub(crate) fn renew(
        &mut self,
        permit: &Mutex<Permit>,
        lease: &Lease,
        expiry: (u64, Instant),
    ) -> Result<(), Error> {
        let current = &self.request.binding;
        let time = now().map_err(Error::Http)?;
        lease
            .validate(&current.origin, time)
            .map_err(|_| Error::Lease)?;
        let known_source = {
            let mut permit = permit.lock().map_err(|_| Error::Lease)?;
            permit
                .authorize(current, time, true, lease.execution_stopped())
                .map_err(Error::Grant)?;
            permit
                .online_source_digest()
                .ok_or(Error::Input)?
                .to_owned()
        };
        let request = package::request::PrepareBody {
            protocol_version: visibility::PREPARE,
            binding: current,
            permissions: &self.request.permissions,
            services: &self.request.services,
            known_source_digest: &known_source,
        };
        self.attempted_expiry = Some(expiry.0);
        let deadline = expiry
            .1
            .min(Instant::now() + Duration::from_millis(expiry.0.saturating_sub(time)));
        let response = package::request::renew(&self.client, lease, &request, deadline)?;
        let response: package::Response =
            crate::json_utf8::from_slice(&response).map_err(|_| Error::Wire)?;
        if response.protocol_version != visibility::PREPARE || !response.source.is_null() {
            return Err(Error::Wire);
        }
        let bytes = otter_core::json_utf8::to_vec(&response.package).map_err(|_| Error::Wire)?;
        let proof = visibility::Package::verify(&bytes, self.pin.issuer()).map_err(Error::Grant)?;
        if !proof.package.device_public_key.is_empty()
            || proof.package.resources != self.resources
            || proof.ports != self.ports
            || proof.visibility != self.visibility
        {
            return Err(Error::Input);
        }
        let mut permit = permit.lock().map_err(|_| Error::Lease)?;
        let time = now().map_err(Error::Http)?;
        lease
            .validate(&current.origin, time)
            .map_err(|_| Error::Lease)?;
        permit
            .replace_online(
                response.grant,
                &proof.package.grant,
                self.pin.issuer(),
                time,
                lease.expires_at_ms(),
                lease.execution_stopped(),
            )
            .map_err(Error::Grant)
    }
}
