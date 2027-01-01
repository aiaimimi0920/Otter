//! Explicit control recovery; return new sequences only on success with matching identity/membership, never guess cursors from 409 bodies.
use super::*;
pub struct Resumed {
    pub snapshot: Snapshot,
    pub control_sequence: u64,
}
impl Control<'_> {
    pub fn resume(
        &self,
        expected: &Identity,
        baseline: RequesterCursor,
        last_frame: u64,
    ) -> Result<Resumed, Error> {
        if baseline.input >= crate::live_input::MAX_SEQUENCE {
            return Err(Error::Cursor);
        }
        let sequence = baseline.next_control()?;
        #[derive(serde::Serialize)]
        struct ResumeOuter<'a> {
            envelope: ResumeEnvelope<'a>,
        }
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ResumeEnvelope<'a> {
            protocol_version: &'static str,
            session_id: &'a str,
            epoch: u64,
            sequence: u64,
            message_type: &'static str,
            payload: ResumePayload<'a>,
        }
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ResumePayload<'a> {
            last_control_sequence: u64,
            last_frame_id: u64,
            last_input_sequence: u64,
            requester_device_id: &'a str,
        }
        let body = otter_core::json_utf8::to_vec(&ResumeOuter {
            envelope: ResumeEnvelope {
                protocol_version: protocol::PROTOCOL,
                session_id: expected.session(),
                epoch: expected.epoch(),
                sequence,
                message_type: "resume_request",
                payload: ResumePayload {
                    last_control_sequence: baseline.control,
                    last_frame_id: last_frame,
                    last_input_sequence: baseline.input,
                    requester_device_id: self.session.device_id(),
                },
            },
        })
        .map_err(|_| Error::Input)?;
        let bytes = self.send(
            "POST",
            &path(expected.session(), Some("resume"))?,
            &body,
            Duration::from_secs(10),
        )?;
        let snapshot = Snapshot::parse(&bytes, expected.session()).map_err(Error::Protocol)?;
        snapshot
            .renewal(expected, self.session.device_id())
            .map_err(Error::Protocol)?;
        Ok(Resumed {
            snapshot,
            control_sequence: sequence,
        })
    }
}
