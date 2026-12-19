//! Fixed Tile device routes; send every write once, without exposing administrator layout APIs to terminals.
use super::*;
use crate::tile_wire::{
    self as wire, Endpoint, PresentationReport, PresenterLease, SceneReport, State,
};
#[path = "tile_surface_http.rs"]
mod surface;
impl Control<'_> {
    pub(crate) fn wall_state(&self) -> Result<State, Error> {
        let bytes = self.send_limited(
            "GET",
            "/v1/walls/state",
            &[],
            Duration::from_secs(3),
            10 * 1024 * 1024,
        )?;
        State::parse(&bytes).map_err(|_| Error::Input)
    }
    pub(crate) fn wall_register(&self, revision: u64, endpoint: &Endpoint) -> Result<State, Error> {
        if endpoint.device_id != self.session.device_id() {
            return Err(Error::Input);
        }
        let body = otter_core::json_vec_obj! {
            "baseRevision" => revision,
            "endpoint" => endpoint,
        }
        .map_err(|_| Error::Input)?;
        let bytes = self.send_limited(
            "POST",
            "/v1/walls/endpoints/register",
            &body,
            Duration::from_secs(3),
            10 * 1024 * 1024,
        )?;
        State::parse(&bytes).map_err(|_| Error::Input)
    }
    pub(crate) fn wall_connect(&self, endpoint: &str) -> Result<PresenterLease, Error> {
        if !wire::identifier(endpoint) {
            return Err(Error::Input);
        }
        let bytes = self.wall_post(
            "/v1/walls/connect",
            otter_core::json_vec_obj! { "endpointId" => endpoint },
            Duration::from_secs(3),
            4096,
        )?;
        let lease: PresenterLease =
            crate::json_utf8::from_slice(&bytes).map_err(|_| Error::Input)?;
        if lease.protocol_version != wire::PROTOCOL
            || !wire::identifier(&lease.lease_id)
            || !(1..=60_000).contains(&lease.lease_ttl_ms)
        {
            return Err(Error::Input);
        }
        Ok(lease)
    }
    pub(crate) fn wall_heartbeat(
        &self,
        endpoint: &str,
        lease: &str,
        sequence: u64,
        applied: Option<u64>,
        presentation: Option<&PresentationReport>,
        scene: Option<&SceneReport>,
    ) -> Result<(), Error> {
        let mut fields: Vec<(&str, &dyn otter_core::json_utf8::JsonField)> = vec![
            ("endpointId", &endpoint),
            ("leaseId", &lease),
            ("sequence", &sequence),
            ("appliedRevision", &applied),
        ];
        if let Some(p) = &presentation {
            fields.push(("presentation", p));
        }
        if let Some(s) = &scene {
            fields.push(("scene", s));
        }
        let bytes = self.wall_post(
            "/v1/walls/heartbeat",
            otter_core::json_utf8::encode_obj(&fields),
            Duration::from_secs(3),
            4096,
        )?;
        wall_ack(&bytes)
    }
    pub(crate) fn wall_disconnect(&self, endpoint: &str, lease: &str) -> Result<(), Error> {
        let bytes = self.wall_post(
            "/v1/walls/disconnect",
            otter_core::json_vec_obj! { "endpointId" => endpoint, "leaseId" => lease },
            Duration::from_secs(1),
            4096,
        )?;
        wall_ack(&bytes)
    }
    pub(crate) fn wall_identification_report(
        &self,
        report: &crate::tile_identification::Report,
    ) -> Result<(), Error> {
        let id = &report.identity;
        if !wire::identifier(&id.endpoint)
            || !wire::identifier(&id.lease)
            || !wire::identifier(&id.request)
        {
            return Err(Error::Input);
        }
        let outcome = report.outcome.wire();
        wall_ack(&self.wall_post(
            "/v1/walls/endpoints/identify/report",
            otter_core::json_vec_obj! {
                "endpointId" => id.endpoint,
                "leaseId" => id.lease,
                "outcome" => outcome,
                "requestId" => id.request,
            },
            Duration::from_secs(2),
            4096,
        )?)
    }
    pub(crate) fn wall_image(
        &self,
        endpoint: &str,
        lease: &str,
        revision: u64,
        id: &str,
    ) -> Result<crate::image_decode::Image, Error> {
        if !wire::image_id(id) {
            return Err(Error::Input);
        }
        let bytes = self.wall_post(
            "/v1/walls/images/read",
            otter_core::json_vec_obj! {
                "endpointId" => endpoint,
                "leaseId" => lease,
                "resourceId" => id,
                "revision" => revision,
            },
            Duration::from_secs(8),
            24 * 1024 * 1024,
        )?;
        crate::tile_image::decode(&bytes, id, || self.cancel.is_stopped()).map_err(|_| Error::Input)
    }
    fn wall_post(
        &self,
        path: &str,
        body: serde_json::Result<Vec<u8>>,
        timeout: Duration,
        limit: usize,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let body = body.map_err(|_| Error::Input)?;
        if body.len() > 512 * 1024 {
            return Err(Error::Input);
        }
        self.send_limited("POST", path, &body, timeout, limit)
    }
}
fn wall_ack(bytes: &[u8]) -> Result<(), Error> {
    struct Ack {
        protocol_version: String,
        accepted: bool,
    }
    otter_core::impl_json_object! {
        for Ack (deny_unknown) {
            req "protocolVersion" => protocol_version: String,
            req "accepted" => accepted: bool,
        }
    }
    let ack: Ack = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Input)?;
    if ack.protocol_version != wire::PROTOCOL || !ack.accepted {
        return Err(Error::Input);
    }
    Ok(())
}
