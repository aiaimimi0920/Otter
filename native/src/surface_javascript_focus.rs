//! Private per-operation focus requests; accept no HWNDs, paths, remote actions, or activation permissions.
use crate::surface_javascript_wire as wire;
use serde::Serialize;
#[derive(Debug, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub target: String,
    pub focus: bool,
}
otter_core::impl_json_object! {
    for Request (deny_unknown) {
        req "target" => target: String,
        req "focus" => focus: bool,
    }
}
pub(crate) fn validate(requests: &[Request]) -> std::io::Result<()> {
    if requests.len() > 32
        || requests
            .iter()
            .any(|item| !crate::surface_javascript_event::safe(&item.target))
    {
        return Err(wire::invalid());
    }
    Ok(())
}
