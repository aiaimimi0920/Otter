//! Fixed Device POST for Wall actions; send once without uncertain-outcome replay or borrowing ordinary Surface attachment eligibility.
use super::*;
use crate::{
    surface_action_ack::Ack,
    tile_surface_actions::{Command, Kind},
    tile_surface_wire::State,
};
impl Control<'_> {
    pub(crate) fn wall_surface_command(
        &self,
        command: &Command,
        state: &State,
    ) -> Result<Ack, Error> {
        let a = &command.anchor;
        let pixel = otter_core::json_raw_obj! { "x" => a.pixel[0], "y" => a.pixel[1] }
            .map_err(|_| Error::Input)?;
        let (path, body, event) = match &command.kind {
            Kind::Event(event) => {
                let seq = state
                    .sequence
                    .checked_add(1)
                    .filter(|n| *n <= wire::MAX_SAFE)
                    .ok_or(Error::Input)?;
                (
                    "/v1/walls/surfaces/event",
                    otter_core::json_vec_obj! {
                        "event" => event,
                        "pixel" => pixel,
                        "placementId" => a.placement,
                        "sequence" => seq,
                        "view" => a.view,
                    },
                    event["eventId"].as_str().ok_or(Error::Input)?,
                )
            }
            Kind::Decision {
                confirmation: c,
                approved,
            } => (
                "/v1/walls/surfaces/confirmation",
                otter_core::json_vec_obj! {
                    "approved" => approved,
                    "confirmationId" => c.confirmation_id,
                    "pixel" => pixel,
                    "placementId" => a.placement,
                    "view" => a.view,
                },
                c.event_id.as_str(),
            ),
            Kind::Cancel { request, event } => (
                "/v1/walls/surfaces/cancel",
                otter_core::json_vec_obj! {
                    "requestId" => request,
                    "view" => a.view,
                },
                event.as_str(),
            ),
        };
        let bytes = self.wall_post(
            path,
            body,
            Duration::from_secs(2),
            crate::surface_action_ack::MAX_ACK_BYTES,
        )?;
        let ack =
            Ack::parse_identity(&bytes, &a.view.instance_id, event).map_err(|_| Error::Input)?;
        let expected = match &command.kind {
            Kind::Event(_) => None,
            Kind::Decision {
                confirmation: c, ..
            } => Some(c.request_id.as_str()),
            Kind::Cancel { request, .. } => Some(request.as_str()),
        };
        if expected.is_some_and(|r| r != ack.request_id()) {
            return Err(Error::Input);
        }
        Ok(ack)
    }
}
