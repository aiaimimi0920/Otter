//! Explicit Source create/close for ordinary capture; only the second explicit menu intent advertises original window-message input capability.
use super::*;
use serde_json::Value;

pub struct Publication {
    session: String,
    hook: String,
    width: u32,
    height: u32,
    window: Option<(String, u32)>,
    interactive: bool,
    observing: bool,
    h264: bool,
    direct_viewer: Option<String>,
    actor: std::sync::atomic::AtomicU64,
}
impl Publication {
    pub fn new(hook: &str, size: [u32; 2], window: Option<(String, u32)>) -> Result<Self, Error> {
        if !protocol::identifier(hook)
            || crate::viewport::checked_image_bytes(size[0], size[1])
                .is_none_or(|n| n > crate::live_relay_frame::MAX_FRAME_BYTES)
            || window
                .as_ref()
                .is_some_and(|(id, pid)| !protocol::identifier(id) || *pid == 0)
        {
            return Err(Error::Input);
        }
        let mut bytes = [0; 24];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| Error::Random)?;
        Ok(Self {
            session: format!("live:{}", URL_SAFE_NO_PAD.encode(bytes)),
            hook: hook.into(),
            width: size[0],
            height: size[1],
            window,
            interactive: false,
            observing: false,
            h264: false,
            direct_viewer: None,
            actor: std::sync::atomic::AtomicU64::new(1),
        })
    }
    pub fn session(&self) -> &str {
        &self.session
    }
    pub(crate) fn allow_interaction(&mut self) -> Result<(), Error> {
        if self.window.is_none() {
            return Err(Error::Input);
        }
        self.interactive = true;
        Ok(())
    }
    pub(crate) fn interactive(&self) -> bool {
        self.interactive
    }
    pub(crate) fn allow_observation(&mut self) -> Result<(), Error> {
        if self.window.is_none() {
            return Err(Error::Input);
        }
        self.observing = true;
        Ok(())
    }
    pub(crate) fn observing(&self) -> bool {
        self.observing
    }
    pub(crate) fn matches_observation(&self, target: &crate::live_window_target::Target) -> bool {
        self.window.as_ref().is_some_and(|(id, pid)| {
            *id == format!("{:x}", target.hwnd().0 as usize) && *pid == target.process_id()
        })
    }
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }
    pub(crate) fn set_h264(&mut self, enabled: bool) {
        self.h264 = enabled;
    }
    pub(crate) fn h264(&self) -> bool {
        self.h264
    }
    pub(crate) fn allow_direct_viewer(&mut self, device: String) -> Result<(), Error> {
        if !protocol::identifier(&device) || self.interactive || self.observing {
            return Err(Error::Input);
        }
        self.direct_viewer = Some(device);
        Ok(())
    }
    /// Direct intent and membership are necessary, not proof of viewer liveness.
    pub(crate) fn board_viewer<'a>(
        &'a self,
        state: &crate::live_relay_viewer_identity::Snapshot,
        source_device: &str,
    ) -> Option<&'a str> {
        let viewer = self.direct_viewer.as_deref()?;
        let id = state.identity();
        if self.window.is_some()
            || self.interactive
            || self.observing
            || viewer == source_device
            || id.session() != self.session
            || id.source_hook() != self.hook
            || id.source_device() != source_device
        {
            return None;
        }
        if state.sole_viewer() != Some(viewer) {
            return None;
        }
        Some(viewer)
    }
    fn source_contract(&self) -> Value {
        let window = self.window.is_some();
        let (id, pid) = self
            .window
            .as_ref()
            .map(|(id, pid)| (id.as_str(), *pid))
            .unwrap_or((&self.session, std::process::id()));
        otter_core::json_obj_lit! {
            "sourceKind" => if window { "window" } else { "region" },
            "sourceWindowIdentity" => otter_core::json_obj_lit! { "windowId" => id, "processId" => pid },
            "sourceRegion" => otter_core::json_obj_lit! { "x" => 0, "y" => 0, "width" => self.width, "height" => self.height },
            "regionAnchor" => if window { "window" } else { "screen" },
            "frameStream" => otter_core::json_obj_lit! {
                "streamId" => format!("stream:{}", self.session),
                "transport" => "websocket_binary",
                "endpoint" => "/v1/live/media",
                "codec" => if self.h264 { "h264" } else { "raw_bgra" },
                "colorSpace" => "srgb",
                "width" => self.width,
                "height" => self.height,
                "targetFps" => if self.h264 { 30 } else { 60 },
                "maxBufferedFrames" => 3,
                "keyframeInterval" => if self.h264 { 30 } else { 1 },
            },
            "interactionCapabilities" => if self.interactive {
                vec!["pointer_move", "pointer_button", "double_click", "drag", "wheel", "keyboard", "cancel"]
            } else {
                Vec::new()
            },
            "observationCapabilities" => if self.observing { vec!["uia_tree"] } else { Vec::new() },
            "triggerBindings" => Vec::<Value>::new(),
        }
    }
    fn body(&self, device: &str, now: u64) -> Value {
        let mut source = self.source_contract();
        if let Value::Object(map) = &mut source {
            otter_core::btree::put_json(map, "protocolVersion", protocol::PROTOCOL.into());
            otter_core::btree::put_json(map, "sessionId", self.session.as_str().into());
            otter_core::btree::put_json(map, "sourceDeviceId", device.into());
            otter_core::btree::put_json(map, "sourceHookId", self.hook.as_str().into());
            otter_core::btree::put_json(map, "viewerDevices", Value::Array(Vec::new()));
            otter_core::btree::put_json(map, "visibilityState", "visible".into());
            let window = self.window.is_some();
            otter_core::btree::put_json(
                map,
                "captureStrategy",
                (if window {
                    "persistent_window_wgc"
                } else {
                    "persistent_display_wgc"
                })
                .into(),
            );
            otter_core::btree::put_json(
                map,
                "renderPreservationStrategy",
                (if window {
                    "visible_offscreen"
                } else {
                    "visible"
                })
                .into(),
            );
            otter_core::btree::put_json(map, "revision", 1.into());
            otter_core::btree::put_json(map, "createdAtMs", now.into());
            otter_core::btree::put_json(map, "lastSeenAtMs", now.into());
        }
        let mut body = otter_core::json_obj_lit! {
            "surfaceInstanceId" => Value::Null,
            "sourceAttachmentId" => Value::Null,
            "envelope" => otter_core::json_obj_lit! {
                "protocolVersion" => protocol::PROTOCOL,
                "sessionId" => self.session.as_str(),
                "epoch" => 1,
                "sequence" => 1,
                "messageType" => "session_start",
                "payload" => otter_core::json_obj_lit! {
                    "requestedByDeviceId" => device,
                    "requestNonce" => format!("request:{}", self.session),
                    "session" => source,
                },
            },
        };
        if let Some(viewer) = &self.direct_viewer {
            if let Value::Object(map) = &mut body {
                otter_core::btree::put_json(map, "directViewerDeviceId", viewer.as_str().into());
            }
        }
        body
    }
}
impl Control<'_> {
    pub fn publish_source(&self, publication: &Publication) -> Result<Snapshot, Error> {
        let expected = publication.body(self.session.device_id(), now()?);
        let bytes = self.send(
            "POST",
            "/v1/live/sessions",
            &crate::json_utf8::to_vec(&expected).map_err(|_| Error::Input)?,
            Duration::from_secs(10),
        )?;
        self.validate_source(
            publication,
            &bytes,
            &expected["envelope"]["payload"]["session"],
            false,
        )
        .map(|(snapshot, _)| snapshot)
    }
    fn validate_source(
        &self,
        publication: &Publication,
        bytes: &[u8],
        expected: &Value,
        allow_updated_triggers: bool,
    ) -> Result<(Snapshot, Value), Error> {
        // Parse typed identity first to preserve duplicate-identity-key rejection; Value itself overwrites duplicate keys.
        let snapshot = Snapshot::parse(bytes, publication.session()).map_err(Error::Protocol)?;
        let id = snapshot.identity();
        if id.source_device() != self.session.device_id()
            || id.source_hook() != publication.hook
            || id.epoch() != 1
        {
            return Err(Error::Input);
        }
        let actual: Value = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Input)?;
        if actual["closed"] != false
            || (actual["directView"] == true) != publication.direct_viewer.is_some()
        {
            return Err(Error::Input);
        }
        // Check more than sessionId; service responses cannot replace capture source/dimensions/codec or advertise unwired capabilities.
        for key in [
            "sourceKind",
            "sourceWindowIdentity",
            "sourceRegion",
            "regionAnchor",
            "frameStream",
            "interactionCapabilities",
            "observationCapabilities",
        ] {
            if actual["session"][key] != expected[key] {
                return Err(Error::Input);
            }
        }
        // Must be empty at creation; authorized viewers may register triggers later for observation sessions.
        // Sources do not consume these bindings, only validate shape; capture contracts/actor cursors retain original checks.
        let triggers = &actual["session"]["triggerBindings"];
        let triggers_match = if allow_updated_triggers {
            triggers.is_array()
        } else {
            triggers == &expected["triggerBindings"]
        };
        if !triggers_match {
            return Err(Error::Input);
        }
        Ok((snapshot, actual))
    }
    fn read_source_snapshot(
        &self,
        publication: &Publication,
        deadline: Instant,
    ) -> Result<Value, Error> {
        let bytes = self.send_until(
            "GET",
            &path(publication.session(), None)?,
            &[],
            deadline,
            protocol::MAX_JSON,
        )?;
        self.validate_source(
            publication,
            &bytes,
            &publication.source_contract(),
            publication.observing,
        )
        .map(|(_, value)| value)
    }
    /// Acknowledge only this send watermark; never adopt server actor/epoch or resend creation/frames.
    pub(crate) fn source_progress(
        &self,
        publication: &Publication,
        sent: u64,
        deadline: Instant,
    ) -> Result<Option<u64>, Error> {
        let value = self.read_source_snapshot(publication, deadline)?;
        let frame = value["lastFrameId"].as_u64().ok_or(Error::Input)?;
        if frame > sent {
            return Err(Error::Cursor);
        }
        match value["sourceConnected"].as_bool() {
            Some(true) => Ok((frame == sent && sent > 0).then_some(frame)),
            Some(false) => Ok(None),
            None => Err(Error::Input),
        }
    }
    pub fn close_source(&self, publication: &Publication) -> Result<(), Error> {
        // Reconcile and close only after joining the observation thread; cancellation/lost ACK cannot guess close=2 from old local cursors.
        if publication.observing {
            self.source_cursor(publication)?;
        }
        let sequence = publication
            .actor
            .load(std::sync::atomic::Ordering::Acquire)
            .checked_add(1)
            .ok_or(Error::Cursor)?;
        let body = otter_core::json_obj_lit! {
            "envelope" => otter_core::json_obj_lit! {
                "protocolVersion" => protocol::PROTOCOL,
                "sessionId" => publication.session.as_str(),
                "epoch" => 1,
                "sequence" => sequence,
                "messageType" => "session_end",
                "payload" => otter_core::json_obj_lit! {
                    "reason" => "closed",
                    "endedByDeviceId" => self.session.device_id(),
                    "detail" => "Otter publisher stopped",
                },
            },
        };
        let bytes = self.send(
            "POST",
            &path(publication.session(), Some("close"))?,
            &crate::json_utf8::to_vec(&body).map_err(|_| Error::Input)?,
            Duration::from_secs(3),
        )?;
        let actual: Value = crate::json_utf8::from_slice(&bytes).map_err(|_| Error::Input)?;
        if actual["closed"] != true
            || actual["epoch"] != 1
            || actual["session"]["sessionId"] != publication.session
            || actual["session"]["sourceDeviceId"] != self.session.device_id()
            || actual["session"]["sourceHookId"] != publication.hook
        {
            return Err(Error::Input);
        }
        Ok(())
    }
}
#[path = "live_source_observation_http.rs"]
mod observation;
pub(crate) use observation::ObservationSubmission;
