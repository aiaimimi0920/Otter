//! Surface-viewer input contract; one serial lease owns dual actor cursors, and HTTP acceptance does not mean Source execution.
use super::*;
use crate::live_input::{Button, Event, MAX_SEQUENCE};
use serde_json::Value;

pub(crate) enum LeaseChange {
    Applied,
    // The rejected POST did not advance either actor sequence.
    AlreadyReleased(RequesterCursor),
}

struct Denied {
    error: Denial,
}
otter_core::impl_json_object! {
    for Denied (allow_unknown) {
        req "error" => error: Denial,
    }
}
struct Denial {
    code: String,
}
otter_core::impl_json_object! {
    for Denial (allow_unknown) {
        req "code" => code: String,
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Capabilities(u16);
impl Capabilities {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        struct Root {
            session: Fields,
        }
        otter_core::impl_json_object! {
            for Root (allow_unknown) {
                req "session" => session: Fields,
            }
        }
        struct Fields {
            interaction_capabilities: Vec<String>,
        }
        otter_core::impl_json_object! {
            for Fields (allow_unknown) {
                def "interactionCapabilities" => interaction_capabilities: Vec<String>,
            }
        }
        let root: Root = protocol::parse(bytes).map_err(Error::Protocol)?;
        let mut bits = 0;
        for name in root.session.interaction_capabilities {
            let bit = match name.as_str() {
                "pointer_move" => 1,
                "pointer_button" => 2,
                "double_click" => 4,
                "drag" => 8,
                "wheel" => 16,
                "keyboard" => 32,
                "cancel" => 64,
                "text" => 128,
                "focus" => 256,
                _ => return Err(Error::Input),
            };
            if bits & bit != 0 {
                return Err(Error::Input);
            }
            bits |= bit;
        }
        Ok(Self(bits))
    }
    pub(crate) fn available(self) -> bool {
        self.0 & 64 != 0 && self.0 & 51 != 0
    }
    pub(crate) fn allows(self, event: Event) -> bool {
        let required = match event {
            Event::Character { .. } | Event::Hover { .. } | Event::Leave => return false,
            Event::Move { .. } => 1,
            Event::Button { double: true, .. } => 2 | 4,
            Event::Button { .. } => 2,
            Event::Wheel { .. } => 16,
            Event::Key { .. } => 32,
        };
        event.valid() && self.0 & required == required
    }
}
pub(crate) struct Binding<'a> {
    pub surface: &'a str,
    pub attachment: &'a str,
}
fn valid_binding(binding: &Binding<'_>, sequence: u64) -> Result<(), Error> {
    if !protocol::identifier(binding.surface)
        || !protocol::identifier(binding.attachment)
        || sequence == 0
        || sequence > MAX_SEQUENCE
    {
        return Err(Error::Input);
    }
    Ok(())
}
pub(crate) fn event_payload(event: Event) -> Result<Value, Error> {
    if !event.valid() {
        return Err(Error::Input);
    }
    let (kind, data) = match event {
        Event::Character { .. } | Event::Hover { .. } | Event::Leave => return Err(Error::Input),
        Event::Move { point: [x, y] } => (
            "mouse_move",
            otter_core::json_obj_lit! { "x" => x, "y" => y },
        ),
        Event::Button {
            point: [x, y],
            button,
            down,
            double,
        } => (
            "mouse_button",
            otter_core::json_obj_lit! {
                "x" => x,
                "y" => y,
                "button" => match button {
                    Button::Left => "left",
                    Button::Middle => "middle",
                    Button::Right => "right",
                },
                "state" => if down { "pressed" } else { "released" },
                "clickCount" => if double { 2 } else { 1 },
            },
        ),
        Event::Wheel {
            point: [x, y],
            delta,
            horizontal,
        } => (
            "wheel",
            otter_core::json_obj_lit! {
                "x" => x,
                "y" => y,
                "deltaX" => if horizontal { delta } else { 0 },
                "deltaY" => if horizontal { 0 } else { delta },
            },
        ),
        Event::Key { code, down } => (
            "key",
            otter_core::json_obj_lit! {
                "code" => format!("vk:{code}"),
                "state" => if down { "pressed" } else { "released" },
                "modifiers" => 0,
            },
        ),
    };
    Ok(otter_core::json_obj_lit! { "kind" => kind, "data" => data })
}
impl Control<'_> {
    pub(crate) fn change_viewer_controller(
        &self,
        identity: &Identity,
        binding: Binding<'_>,
        sequence: u64,
        acquire: bool,
    ) -> Result<LeaseChange, Error> {
        valid_binding(&binding, sequence)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ControlLeaseBody<'a> {
            protocol_version: &'static str,
            surface_instance_id: &'a str,
            attachment_id: &'a str,
            epoch: u64,
            sequence: u64,
            action: &'static str,
            lease_duration_ms: u64,
        }
        let body = crate::json_utf8::to_vec(&ControlLeaseBody {
            protocol_version: protocol::PROTOCOL,
            surface_instance_id: binding.surface,
            attachment_id: binding.attachment,
            epoch: identity.epoch(),
            sequence,
            action: if acquire { "acquire" } else { "release" },
            lease_duration_ms: 30_000,
        })
        .map_err(|_| Error::Input)?;
        let (status, bytes) = self.exchange_until(
            "POST",
            &path(identity.session(), Some("control"))?,
            &body,
            deadline,
            protocol::MAX_JSON,
            None,
        )?;
        // The last viewer socket may have dropped on Loom before our release arrives.
        // Never replay it or treat a denial alone as success. Confirm no owner, same
        // membership and epoch, then let the serial sender verify both actor cursors.
        if !acquire
            && status == 403
            && protocol::parse::<Denied>(&bytes)
                .is_ok_and(|denied| denied.error.code == "live_controller_release_denied")
        {
            let current = self.send_until(
                "GET",
                &path(identity.session(), None)?,
                &[],
                deadline,
                protocol::MAX_JSON,
            )?;
            self.validate_controller_reply(identity, false, &current)?;
            let snapshot =
                Snapshot::parse(&current, identity.session()).map_err(Error::Protocol)?;
            let cursor = join::recovery(&current, &snapshot, self.session.device_id())?;
            return Ok(LeaseChange::AlreadyReleased(cursor));
        }
        let bytes = self.validated_response(status, bytes)?;
        self.validate_controller_reply(identity, acquire, &bytes)?;
        Ok(LeaseChange::Applied)
    }
    pub(super) fn validate_controller_reply(
        &self,
        identity: &Identity,
        acquire: bool,
        bytes: &[u8],
    ) -> Result<(), Error> {
        let snapshot = Snapshot::parse(bytes, identity.session()).map_err(Error::Protocol)?;
        snapshot
            .renewal(identity, self.session.device_id())
            .map_err(Error::Protocol)?;
        struct Root {
            session: Fields,
        }
        otter_core::impl_json_object! {
            for Root (allow_unknown) {
                req "session" => session: Fields,
            }
        }
        struct Fields {
            controller_device: Option<String>,
        }
        otter_core::impl_json_object! {
            for Fields (allow_unknown) {
                def "controllerDevice" => controller_device: Option<String>,
            }
        }
        let actual: Root = protocol::parse(bytes).map_err(Error::Protocol)?;
        if actual.session.controller_device.as_deref() != acquire.then(|| self.session.device_id())
        {
            return Err(Error::Input);
        }
        Ok(())
    }
    pub(crate) fn forward_window_input(
        &self,
        identity: &Identity,
        binding: Binding<'_>,
        cursor: RequesterCursor,
        event: Event,
    ) -> Result<u64, Error> {
        valid_binding(&binding, cursor.control)?;
        if cursor.input == 0 || cursor.input > MAX_SEQUENCE {
            return Err(Error::Input);
        }
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct InputBody<'a> {
            surface_instance_id: &'a str,
            attachment_id: &'a str,
            envelope: Value,
        }
        let body = crate::json_utf8::to_vec(&InputBody {
            surface_instance_id: binding.surface,
            attachment_id: binding.attachment,
            envelope: self.window_input_envelope(identity, cursor, event)?,
        })
        .map_err(|_| Error::Input)?;
        let bytes = self.send(
            "POST",
            &path(identity.session(), Some("input"))?,
            &body,
            Duration::from_secs(3),
        )?;
        Self::validate_input_reply(&bytes)
    }
    pub(super) fn window_input_envelope(
        &self,
        identity: &Identity,
        cursor: RequesterCursor,
        event: Event,
    ) -> Result<Value, Error> {
        if cursor.control == 0
            || cursor.control > MAX_SEQUENCE
            || cursor.input == 0
            || cursor.input > MAX_SEQUENCE
        {
            return Err(Error::Cursor);
        }
        Ok(otter_core::json_obj_lit! {
            "protocolVersion" => protocol::PROTOCOL,
            "sessionId" => identity.session(),
            "epoch" => identity.epoch(),
            "sequence" => cursor.control,
            "messageType" => "input_event",
            "payload" => otter_core::json_obj_lit! {
                "inputSequence" => cursor.input,
                "issuedAtMs" => now()?,
                "sourceDeviceId" => self.session.device_id(),
                "kind" => event_payload(event)?,
            },
        })
    }
    pub(super) fn validate_input_reply(bytes: &[u8]) -> Result<u64, Error> {
        struct Ack {
            protocol_version: String,
            accepted_sequence: u64,
        }
        otter_core::impl_json_object! {
            for Ack (deny_unknown) {
                req "protocolVersion" => protocol_version: String,
                req "acceptedSequence" => accepted_sequence: u64,
            }
        }
        let ack: Ack = protocol::parse(bytes).map_err(Error::Protocol)?;
        if ack.protocol_version != protocol::PROTOCOL
            || ack.accepted_sequence == 0
            || ack.accepted_sequence > MAX_SEQUENCE
        {
            return Err(Error::Cursor);
        }
        Ok(ack.accepted_sequence)
    }
}
