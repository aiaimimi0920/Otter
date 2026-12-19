//! Private persistent JS session frames; check lengths upfront, let the parent match sequences, and accept no paths/host APIs.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Read, Write};
pub(crate) const MAX_FRAME: usize = 4 * 1024 * 1024;
pub(crate) const MAX_SOURCE: usize = 1024 * 1024;
#[path = "surface_javascript_canvas_wire.rs"]
pub(crate) mod canvas;
#[path = "surface_javascript_focus.rs"]
pub(crate) mod focus;
#[path = "surface_javascript_images.rs"]
pub(crate) mod images;
#[path = "surface_javascript_result.rs"]
pub(crate) mod result;
#[path = "surface_javascript_service_wire.rs"]
pub mod service;
#[path = "surface_javascript_text_input.rs"]
mod text_input;
pub(crate) use text_input::{InputPhase, TextInput};
#[path = "surface_javascript_local_input.rs"]
mod local_input;
pub(crate) use local_input::{KeyPhase, KeyboardInput, LocalInput};
#[path = "surface_javascript_pointer_input.rs"]
mod pointer_input;
pub(crate) use pointer_input::{PointerInput, PointerPhase};
#[path = "surface_javascript_hover_input.rs"]
mod hover_input;
pub(crate) use hover_input::HoverInput;
#[cfg(test)]
#[path = "surface_javascript_diagnostics.rs"]
pub(crate) mod diagnostics;
#[derive(Serialize)]
pub(crate) struct Request {
    pub sequence: u64,
    pub viewport: Option<crate::surface_viewport::Viewport>,
    pub command: Command,
}
otter_core::impl_json_object! {
    for Request (deny_unknown) {
        req "sequence" => sequence: u64,
        def "viewport" => viewport: Option<crate::surface_viewport::Viewport>,
        req "command" => command: Command,
    }
}
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Command {
    InstallImages {
        headers: Vec<images::Header>,
    },
    Mount {
        source: String,
        snapshot: Value,
        resources: Value,
    },
    Update {
        snapshot: Value,
        resources: Value,
    },
    SelectView {
        #[serde(rename = "viewId")]
        view_id: crate::art_surface_views::Id,
    },
    Click {
        target: String,
    },
    LocalInput {
        input: LocalInput,
    },
    LiveTrigger {
        event: Box<crate::art_live_trigger::Event>,
    },
    AnimationFrame,
    TimerTick,
    Suspend,
    Resume,
    Dispose,
}
impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CmdVisitor;
        impl<'de> serde::de::Visitor<'de> for CmdVisitor {
            type Value = Command;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                otter_core::json_obj::expect_object(f)
            }
            #[inline(never)]
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use otter_core::json_obj as jo;
                const ALL: &[&str] = &[
                    "type",
                    "headers",
                    "source",
                    "snapshot",
                    "resources",
                    "viewId",
                    "target",
                    "input",
                    "event",
                ];
                fn lookup(k: &str) -> Option<usize> {
                    match k {
                        "type" => Some(0),
                        "headers" => Some(1),
                        "source" => Some(2),
                        "snapshot" => Some(3),
                        "resources" => Some(4),
                        "viewId" => Some(5),
                        "target" => Some(6),
                        "input" => Some(7),
                        "event" => Some(8),
                        _ => None,
                    }
                }
                struct Slots {
                    tag: Option<String>,
                    headers: Option<Vec<images::Header>>,
                    source: Option<String>,
                    snapshot: Option<Value>,
                    resources: Option<Value>,
                    view_id: Option<crate::art_surface_views::Id>,
                    target: Option<String>,
                    input: Option<LocalInput>,
                    event: Option<Box<crate::art_live_trigger::Event>>,
                }
                let mut s = Slots {
                    tag: None,
                    headers: None,
                    source: None,
                    snapshot: None,
                    resources: None,
                    view_id: None,
                    target: None,
                    input: None,
                    event: None,
                };
                let mut seen = 0u64;
                while let Some(idx) = jo::next_key_idx(&mut map, lookup, Some(ALL))? {
                    match idx {
                        0 => jo::set_field(&mut map, &mut s.tag, &mut seen, 0, "type")?,
                        1 => jo::set_field(&mut map, &mut s.headers, &mut seen, 1, "headers")?,
                        2 => jo::set_field(&mut map, &mut s.source, &mut seen, 2, "source")?,
                        3 => jo::set_field(&mut map, &mut s.snapshot, &mut seen, 3, "snapshot")?,
                        4 => jo::set_field(&mut map, &mut s.resources, &mut seen, 4, "resources")?,
                        5 => jo::set_field(&mut map, &mut s.view_id, &mut seen, 5, "viewId")?,
                        6 => jo::set_field(&mut map, &mut s.target, &mut seen, 6, "target")?,
                        7 => jo::set_field(&mut map, &mut s.input, &mut seen, 7, "input")?,
                        8 => jo::set_field(&mut map, &mut s.event, &mut seen, 8, "event")?,
                        _ => unreachable!(),
                    }
                }
                let Some(tag) = s.tag.as_deref() else {
                    return Err(jo::miss("type"));
                };
                match tag {
                    "installImages" => {
                        let m = 1 | (1 << 1);
                        jo::check_variant_mask(seen, m, m, ALL, &["type", "headers"])?;
                        match s {
                            Slots {
                                headers: Some(headers),
                                ..
                            } => Ok(Command::InstallImages { headers }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "mount" => {
                        let m = 1 | (1 << 2) | (1 << 3) | (1 << 4);
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &["type", "source", "snapshot", "resources"],
                        )?;
                        match s {
                            Slots {
                                source: Some(source),
                                snapshot: Some(snapshot),
                                resources: Some(resources),
                                ..
                            } => Ok(Command::Mount {
                                source,
                                snapshot,
                                resources,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "update" => {
                        let m = 1 | (1 << 3) | (1 << 4);
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &["type", "snapshot", "resources"],
                        )?;
                        match s {
                            Slots {
                                snapshot: Some(snapshot),
                                resources: Some(resources),
                                ..
                            } => Ok(Command::Update {
                                snapshot,
                                resources,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "selectView" => {
                        let m = 1 | (1 << 5);
                        jo::check_variant_mask(seen, m, m, ALL, &["type", "viewId"])?;
                        match s {
                            Slots {
                                view_id: Some(view_id),
                                ..
                            } => Ok(Command::SelectView { view_id }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "click" => {
                        let m = 1 | (1 << 6);
                        jo::check_variant_mask(seen, m, m, ALL, &["type", "target"])?;
                        match s {
                            Slots {
                                target: Some(target),
                                ..
                            } => Ok(Command::Click { target }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "localInput" => {
                        let m = 1 | (1 << 7);
                        jo::check_variant_mask(seen, m, m, ALL, &["type", "input"])?;
                        match s {
                            Slots {
                                input: Some(input), ..
                            } => Ok(Command::LocalInput { input }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "liveTrigger" => {
                        let m = 1 | (1 << 8);
                        jo::check_variant_mask(seen, m, m, ALL, &["type", "event"])?;
                        match s {
                            Slots {
                                event: Some(event), ..
                            } => Ok(Command::LiveTrigger { event }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "animationFrame" => {
                        jo::check_variant_mask(seen, 1, 1, ALL, &["type"])?;
                        Ok(Command::AnimationFrame)
                    }
                    "timerTick" => {
                        jo::check_variant_mask(seen, 1, 1, ALL, &["type"])?;
                        Ok(Command::TimerTick)
                    }
                    "suspend" => {
                        jo::check_variant_mask(seen, 1, 1, ALL, &["type"])?;
                        Ok(Command::Suspend)
                    }
                    "resume" => {
                        jo::check_variant_mask(seen, 1, 1, ALL, &["type"])?;
                        Ok(Command::Resume)
                    }
                    "dispose" => {
                        jo::check_variant_mask(seen, 1, 1, ALL, &["type"])?;
                        Ok(Command::Dispose)
                    }
                    other => Err(jo::unknown_variant(
                        other,
                        &[
                            "installImages",
                            "mount",
                            "update",
                            "selectView",
                            "click",
                            "localInput",
                            "liveTrigger",
                            "animationFrame",
                            "timerTick",
                            "suspend",
                            "resume",
                            "dispose",
                        ],
                    )),
                }
            }
        }
        deserializer.deserialize_map(CmdVisitor)
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Emitted {
    pub node_id: String,
    pub event: String,
    pub action: String,
    pub class: String,
    pub payload: Value,
}
otter_core::impl_json_object! {
    for Emitted (deny_unknown) {
        req "nodeId" => node_id: String,
        req "event" => event: String,
        req "action" => action: String,
        req "class" => class: String,
        req "payload" => payload: Value,
    }
}
#[derive(Serialize)]
pub(crate) struct Output {
    pub result: Option<result::Request>,
    pub scene: Value,
    pub focus: Vec<focus::Request>,
    #[serde(rename = "defaultAllowed")]
    pub default_allowed: Option<bool>,
    pub canvases: Vec<canvas::CanvasFrame>,
    pub events: Vec<Emitted>,
    pub disposed: bool,
    #[serde(rename = "layoutRead")]
    pub layout_read: bool,
    #[serde(rename = "animationPending")]
    pub animation_pending: bool,
    #[serde(rename = "timerDelayMs")]
    pub timer_delay_ms: Option<u32>,
    #[serde(rename = "resizeObserved")]
    pub resize_observed: bool,
}
otter_core::impl_json_object! {
    for Output (deny_unknown) {
        def "result" => result: Option<result::Request>,
        req "scene" => scene: Value,
        req "focus" => focus: Vec<focus::Request>,
        def "defaultAllowed" => default_allowed: Option<bool>,
        req "canvases" => canvases: Vec<canvas::CanvasFrame>,
        req "events" => events: Vec<Emitted>,
        req "disposed" => disposed: bool,
        req "layoutRead" => layout_read: bool,
        req "animationPending" => animation_pending: bool,
        def "timerDelayMs" => timer_delay_ms: Option<u32>,
        req "resizeObserved" => resize_observed: bool,
    }
}
#[derive(Serialize)]
pub(crate) struct Response {
    pub sequence: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<service::Call>,
    // Failures return only fixed statuses; never leak plugin source, snapshots, or sensitive exception values into parent-side logs.
    pub output: Option<Output>,
    // Only library-test children deliver fixed diagnostics; actual product bytes/protocols gain no such field.
    #[cfg(test)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<diagnostics::Report>,
}
#[cfg(not(test))]
otter_core::impl_json_object! {
    for Response (deny_unknown) {
        req "sequence" => sequence: u64,
        def "service" => service: Option<service::Call>,
        def "output" => output: Option<Output>,
    }
}
#[cfg(test)]
otter_core::impl_json_object! {
    for Response (deny_unknown) {
        req "sequence" => sequence: u64,
        def "service" => service: Option<service::Call>,
        def "output" => output: Option<Output>,
        def "diagnostic" => diagnostic: Option<diagnostics::Report>,
    }
}
pub(crate) fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid JavaScript Surface operation",
    )
}
pub(crate) fn encode(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    crate::json_utf8::JsonByteLimit::vec(MAX_FRAME, &mut output)
        .write_json(value)
        .map_err(|_| invalid())?;
    Ok(output)
}
pub(crate) fn validate_encoded_size(value: &impl Serialize) -> io::Result<()> {
    crate::json_utf8::JsonByteLimit::count(MAX_FRAME)
        .write_json(value)
        .map_err(|_| invalid())
}
fn write_frame(writer: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
    writer.write_all(b"OJS1")?;
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(bytes)?;
    writer.flush()
}
#[inline]
pub(crate) fn write(writer: &mut dyn Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = encode(value)?;
    write_frame(writer, &bytes)
}
pub(crate) fn read<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut header = [0; 8];
    reader.read_exact(&mut header)?;
    let count = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    if &header[..4] != b"OJS1" || count == 0 || count > MAX_FRAME {
        return Err(invalid());
    }
    let mut bytes = vec![0; count];
    reader.read_exact(&mut bytes)?;
    crate::json_utf8::from_slice(&bytes).map_err(|_| invalid())
}
