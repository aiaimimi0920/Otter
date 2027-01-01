//! session_state from authenticated control flow; reason is an optional open string, not an invented removal-reason enum.
use super::*;
use crate::live_relay_viewer_identity::identifier;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Visible,
    Unfocused,
    LogicalMinimized,
    LogicalHidden,
    Restoring,
    CaptureRecovering,
    CaptureFailed,
    Closed,
}
otter_core::impl_json_enum! {
    for Visibility {
        "visible" => Visible,
        "unfocused" => Unfocused,
        "logical_minimized" => LogicalMinimized,
        "logical_hidden" => LogicalHidden,
        "restoring" => Restoring,
        "capture_recovering" => CaptureRecovering,
        "capture_failed" => CaptureFailed,
        "closed" => Closed,
    }
}
struct State {
    revision: u64,
    visibility: Visibility,
    viewers: Vec<String>,
    controller_device_id: Option<String>,
    reason: Option<String>,
}
otter_core::impl_json_object! {
    for State (deny_unknown) {
        req "revision" => revision: u64,
        req "visibility" => visibility: Visibility,
        req "viewers" => viewers: Vec<String>,
        def "controllerDeviceId" => controller_device_id: Option<String>,
        def "reason" => reason: Option<String>,
    }
}
pub(super) struct Reduced {
    pub revision: u64,
    pub visibility: Option<Visibility>,
    pub controller: Option<String>,
    pub closed: bool,
}
pub(super) fn reduce(
    events: &[ControlEvent],
    device: &str,
    revision: u64,
    initial: bool,
    controller: Option<String>,
    visibility: Option<Visibility>,
) -> Result<Reduced, Error> {
    let mut result = Reduced {
        revision,
        visibility,
        controller,
        closed: false,
    };
    if initial && events.is_empty() {
        return Err(Error::Protocol);
    }
    for (index, event) in events.iter().enumerate() {
        if event.kind() != "session_state" {
            if initial && index == 0 {
                return Err(Error::Protocol);
            }
            continue;
        }
        let state: State = serde_json::from_str(event.payload()).map_err(|_| Error::Protocol)?;
        if state.revision < result.revision
            || state.revision == 0
            || state.viewers.iter().any(|id| !identifier(id))
            || state
                .controller_device_id
                .as_ref()
                .is_some_and(|id| !identifier(id))
        {
            return Err(Error::Protocol);
        }
        if initial
            && index == 0
            && (state.revision != revision
                || state.reason.as_deref() != Some("viewer_joined")
                || !state.viewers.iter().any(|id| id == device))
        {
            return Err(Error::Protocol);
        }
        result.closed |=
            state.visibility == Visibility::Closed || !state.viewers.iter().any(|id| id == device);
        result.revision = state.revision;
        result.visibility = Some(state.visibility);
        result.controller = state.controller_device_id;
    }
    Ok(result)
}
