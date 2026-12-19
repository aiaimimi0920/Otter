//! Bounded immutable Wall v1 snapshot; images/raw/PNG are implemented, without fabricated Art or input attachments.
use serde::Serialize;
#[path = "tile_wire_validation.rs"]
pub mod validation;
pub const PROTOCOL: &str = "loom.wall.v1";
pub const MAX_PIXELS: u64 = 16_777_216;
pub const MAX_SAFE: u64 = 9_007_199_254_740_991;
pub type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub protocol_version: String,
    pub endpoint_id: String,
    pub device_id: String,
    pub output_id: String,
    pub pixel_size: Size,
    pub render_modes: Vec<String>,
    pub input_capabilities: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<Display>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_presentation: Option<bool>,
}
otter_core::impl_json_object! {
    for Endpoint (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "endpointId" => endpoint_id: String,
        req "deviceId" => device_id: String,
        req "outputId" => output_id: String,
        req "pixelSize" => pixel_size: Size,
        req "renderModes" => render_modes: Vec<String>,
        req "inputCapabilities" => input_capabilities: Vec<String>,
        def "display" => display: Option<Display>,
        def "scheduledPresentation" => scheduled_presentation: Option<bool>,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub name: String,
    pub can_identify: bool,
}
otter_core::impl_json_object! {
    for Display (deny_unknown) {
        req "name" => name: String,
        req "canIdentify" => can_identify: bool,
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}
otter_core::impl_json_object! {
    for Size (deny_unknown) {
        req "width" => width: u32,
        req "height" => height: u32,
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
otter_core::impl_json_object! {
    for Rect (deny_unknown) {
        req "x" => x: f64,
        req "y" => y: f64,
        req "width" => width: f64,
        req "height" => height: f64,
    }
}
impl Rect {
    pub fn contains(&self, other: &Self) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x + other.width <= self.x + self.width
            && other.y + other.height <= self.y + self.height
    }
    pub fn intersects(&self, b: &Self) -> bool {
        self.x < b.x + b.width
            && b.x < self.x + self.width
            && self.y < b.y + b.height
            && b.y < self.y + self.height
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum Rotation {
    #[serde(rename = "deg0")]
    Zero,
    #[serde(rename = "deg90")]
    Right,
    #[serde(rename = "deg180")]
    Half,
    #[serde(rename = "deg270")]
    Left,
}
otter_core::impl_json_enum! {
    for Rotation {
        "deg0" => Zero,
        "deg90" => Right,
        "deg180" => Half,
        "deg270" => Left,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    pub tile_id: String,
    pub endpoint_id: String,
    pub rect: Rect,
    pub rotation: Rotation,
}
otter_core::impl_json_object! {
    for Tile (deny_unknown) {
        req "tileId" => tile_id: String,
        req "endpointId" => endpoint_id: String,
        req "rect" => rect: Rect,
        req "rotation" => rotation: Rotation,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Source {
    pub kind: String,
    pub id: String,
}
otter_core::impl_json_object! {
    for Source (deny_unknown) {
        req "kind" => kind: String,
        req "id" => id: String,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub placement_id: String,
    pub source: Source,
    pub rect: Rect,
    pub source_crop: Rect,
    pub z_index: i32,
    pub interactive: bool,
}
otter_core::impl_json_object! {
    for Placement (deny_unknown) {
        req "placementId" => placement_id: String,
        req "source" => source: Source,
        req "rect" => rect: Rect,
        req "sourceCrop" => source_crop: Rect,
        req "zIndex" => z_index: i32,
        req "interactive" => interactive: bool,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub protocol_version: String,
    pub wall_id: String,
    pub revision: u64,
    pub bounds: Rect,
    pub tiles: Vec<Tile>,
    pub placements: Vec<Placement>,
}
otter_core::impl_json_object! {
    for Layout (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "wallId" => wall_id: String,
        req "revision" => revision: u64,
        req "bounds" => bounds: Rect,
        req "tiles" => tiles: Vec<Tile>,
        req "placements" => placements: Vec<Placement>,
    }
}
#[derive(Clone, Debug)]
pub struct State {
    pub protocol_version: String,
    pub revision: u64,
    pub endpoints: Vec<EndpointStatus>,
    pub layouts: Vec<Layout>,
    pub presentations: Vec<Presentation>,
    pub timing: Option<Timing>,
}
otter_core::impl_json_object! {
    for State (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "revision" => revision: u64,
        req "endpoints" => endpoints: Vec<EndpointStatus>,
        req "layouts" => layouts: Vec<Layout>,
        def "presentations" => presentations: Vec<Presentation>,
        def "timing" => timing: Option<Timing>,
    }
}
#[derive(Clone, Debug)]
pub struct EndpointStatus {
    pub endpoint: Endpoint,
    pub online: bool,
    pub applied_revision: Option<u64>,
    pub presentation: Option<PresentationReport>,
    pub identification: Option<Identification>,
    pub scene: Option<SceneReport>,
}
otter_core::impl_json_object! {
    for EndpointStatus (deny_unknown) {
        req "endpoint" => endpoint: Endpoint,
        req "online" => online: bool,
        req "appliedRevision" => applied_revision: Option<u64>,
        def "presentation" => presentation: Option<PresentationReport>,
        def "identification" => identification: Option<Identification>,
        def "scene" => scene: Option<SceneReport>,
    }
}
#[derive(Clone, Debug)]
pub struct Identification {
    pub request_id: String,
    pub remaining_ms: u64,
    pub applied: bool,
}
otter_core::impl_json_object! {
    for Identification (deny_unknown) {
        req "requestId" => request_id: String,
        req "remainingMs" => remaining_ms: u64,
        req "applied" => applied: bool,
    }
}
#[derive(Clone, Debug)]
pub struct Presentation {
    pub wall_id: String,
    pub revision: u64,
    pub mode: Mode,
}
otter_core::impl_json_object! {
    for Presentation (deny_unknown) {
        req "wallId" => wall_id: String,
        req "revision" => revision: u64,
        req "mode" => mode: Mode,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Frozen,
    Black,
}
otter_core::impl_json_enum! {
    for Mode { "frozen" => Frozen, "black" => Black }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresentationReport {
    pub revision: u64,
    pub outcome: String,
}
otter_core::impl_json_object! {
    for PresentationReport (deny_unknown) {
        req "revision" => revision: u64,
        req "outcome" => outcome: String,
    }
}
#[derive(Clone, Debug)]
pub struct Timing {
    pub clock_id: String,
    pub server_time_ms: u64,
    pub scenes: Vec<Scene>,
}
otter_core::impl_json_object! {
    for Timing (deny_unknown) {
        req "clockId" => clock_id: String,
        req "serverTimeMs" => server_time_ms: u64,
        req "scenes" => scenes: Vec<Scene>,
    }
}
#[derive(Clone, Debug)]
pub struct Scene {
    pub wall_id: String,
    pub revision: u64,
    pub prepared_at_ms: u64,
    pub activate_at_ms: u64,
}
otter_core::impl_json_object! {
    for Scene (deny_unknown) {
        req "wallId" => wall_id: String,
        req "revision" => revision: u64,
        req "preparedAtMs" => prepared_at_ms: u64,
        req "activateAtMs" => activate_at_ms: u64,
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneReport {
    pub revision: u64,
    pub prepared: bool,
    pub applied_at_ms: Option<u64>,
    pub clock_uncertainty_ms: Option<u64>,
}
otter_core::impl_json_object! {
    for SceneReport (deny_unknown) {
        req "revision" => revision: u64,
        req "prepared" => prepared: bool,
        req "appliedAtMs" => applied_at_ms: Option<u64>,
        req "clockUncertaintyMs" => clock_uncertainty_ms: Option<u64>,
    }
}
pub struct PresenterLease {
    pub protocol_version: String,
    pub lease_id: String,
    pub lease_ttl_ms: u64,
}
otter_core::impl_json_object! {
    for PresenterLease (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "leaseId" => lease_id: String,
        req "leaseTtlMs" => lease_ttl_ms: u64,
    }
}
pub fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:/-".contains(&b))
}
pub fn image_id(s: &str) -> bool {
    s.len() == 71
        && s.starts_with("sha256:")
        && s.as_bytes()[7..]
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}
impl State {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > 10 * 1024 * 1024 {
            return Err("tile_state_limit");
        }
        let state: Self = crate::json_utf8::from_slice(bytes).map_err(|_| "tile_state_invalid")?;
        validation::state(&state)?;
        Ok(state)
    }
}
impl Endpoint {
    pub fn image(device: &str, output: &crate::tile_outputs::TileOutput) -> Self {
        use sha2::{Digest, Sha256};
        Self {
            protocol_version: PROTOCOL.into(),
            endpoint_id: format!(
                "tile-{:x}",
                Sha256::digest(format!("{device}\n{}", output.output_id))
            ),
            device_id: device.into(),
            output_id: output.output_id.clone(),
            pixel_size: Size {
                width: output.width,
                height: output.height,
            },
            render_modes: vec!["image".into(), "raw_bgra".into(), "surface_v1".into()],
            input_capabilities: vec!["pointer".into()],
            display: Some(Display {
                name: output.name.clone(),
                can_identify: true,
            }),
            scheduled_presentation: Some(true),
        }
    }
}
