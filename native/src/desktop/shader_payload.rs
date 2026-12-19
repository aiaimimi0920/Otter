//! Released official Loom primary ports to verbatim Shader content; no alternate-port scanning or loading resources named by content.
use super::loom_output_batch::{Batch, Output};
use serde_json::Value;
use std::collections::BTreeMap;
#[path = "shader_payload_decode.rs"]
mod decode;

#[derive(Debug, PartialEq)]
pub enum Error {
    Unsupported,
    Source,
    Bindings,
    Budget,
    Cancelled,
    Decode,
    Dimensions,
    Admission,
}
pub(super) struct Payload {
    kind: String,
    pub(super) abi: Option<String>,
    pub source: String,
    pub vertex_shader: String,
    pub fragment_shader: String,
    pub uniforms: BTreeMap<String, f32>,
    pub textures: BTreeMap<String, String>,
    success: Option<bool>,
}
otter_core::impl_json_object! {
    for Payload (allow_unknown) {
        req "type" => kind: String,
        def "abi" => abi: Option<String>,
        def "source" => source: String [with decode::source],
        def "vertex_shader" => vertex_shader: String [with decode::source],
        def "fragment_shader" => fragment_shader: String [with decode::source],
        def "uniforms" => uniforms: BTreeMap<String, f32> [with decode::uniforms],
        def "textures" => textures: BTreeMap<String, String> [with decode::textures],
        def "success" => success: Option<bool>,
    }
}
impl Payload {
    pub fn is_native(&self) -> bool {
        self.abi.as_deref() == Some(crate::shader_hlsl::ABI)
    }
    pub fn from_batch(batch: Batch) -> Result<Self, Error> {
        let (mut ports, primary) = batch.into_ports();
        let Output::Value(value) = ports.swap_remove(primary).value else {
            return Err(Error::Unsupported);
        };
        Self::from_value(value)
    }
    fn from_direct_object(mut map: serde_json::Map<String, Value>) -> Result<Self, Error> {
        if map
            .get("textures")
            .and_then(Value::as_object)
            .is_some_and(|m| m.len() > 31)
            || map
                .get("uniforms")
                .and_then(Value::as_object)
                .is_some_and(|m| m.len() > 256)
        {
            return Err(Error::Bindings);
        }
        let mut take_source = |key: &str| match map.remove(key) {
            None => Ok(String::new()),
            Some(Value::String(s)) => {
                if decode::valid_source(&s) {
                    Ok(s)
                } else {
                    Err(Error::Source)
                }
            }
            Some(_) => Err(Error::Unsupported),
        };
        let vertex_shader = take_source("vertex_shader")?;
        let fragment_shader = take_source("fragment_shader")?;
        let source = take_source("source")?;
        let abi = match map.remove("abi") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s),
            Some(_) => return Err(Error::Unsupported),
        };
        let uniforms = match map.remove("uniforms") {
            None => BTreeMap::new(),
            Some(Value::Object(u_map)) => {
                let mut out = BTreeMap::new();
                for (name, val) in u_map {
                    if crate::shader_angle::name(&name).is_err() {
                        return Err(Error::Unsupported);
                    }
                    let num = val
                        .as_f64()
                        .map(|n| n as f32)
                        .filter(|n| n.is_finite())
                        .ok_or(Error::Unsupported)?;
                    out.insert(name, num);
                }
                out
            }
            Some(_) => return Err(Error::Unsupported),
        };
        let textures = match map.remove("textures") {
            None => BTreeMap::new(),
            Some(Value::Object(t_map)) => {
                let mut out = BTreeMap::new();
                for (name, val) in t_map {
                    if crate::shader_angle::name(&name).is_err() {
                        return Err(Error::Unsupported);
                    }
                    let Value::String(target) = val else {
                        return Err(Error::Unsupported);
                    };
                    otter_core::btree::str_insert(&mut out, name, target);
                }
                out
            }
            Some(_) => return Err(Error::Unsupported),
        };
        let success = match map.remove("success") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(b),
            Some(_) => return Err(Error::Unsupported),
        };
        Ok(Self {
            kind: "shader".into(),
            abi,
            source,
            vertex_shader,
            fragment_shader,
            uniforms,
            textures,
            success,
        })
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        let payload: Self = if value["type"].as_str() == Some("shader") {
            let Value::Object(map) = value else {
                return Err(Error::Unsupported);
            };
            Self::from_direct_object(map)?
        } else {
            let text = value["content"]
                .get(0)
                .and_then(|first| first["text"].as_str())
                .filter(|text| text.len() <= 64 * 1024 * 1024)
                .ok_or(Error::Unsupported)?;
            // Deserialize count-limited fields directly, without expanding wrapper text into another unbounded Value tree first.
            serde_json::from_str(text).map_err(|_| Error::Unsupported)?
        };
        if payload.kind != "shader" || payload.success == Some(false) {
            return Err(Error::Unsupported);
        }
        let sources = if payload.is_native() {
            if !payload.vertex_shader.is_empty() || !payload.fragment_shader.is_empty() {
                return Err(Error::Unsupported);
            }
            vec![&payload.source]
        } else {
            if payload.abi.is_some() || !payload.source.is_empty() {
                return Err(Error::Unsupported);
            }
            vec![&payload.vertex_shader, &payload.fragment_shader]
        };
        for source in sources {
            if source.is_empty()
                || source.len() > crate::shader_worker_wire::MAX_SOURCE
                || source.contains('\0')
            {
                return Err(Error::Source);
            }
        }
        if payload.textures.len() > 31 || payload.uniforms.len() > 256 {
            return Err(Error::Bindings);
        }
        for (name, value) in &payload.uniforms {
            if crate::shader_angle::name(name).is_err() || !value.is_finite() {
                return Err(Error::Bindings);
            }
        }
        for name in payload.textures.keys() {
            if name == "input" || crate::shader_angle::name(name).is_err() {
                // Legacy asynchronous response.input races with external input; the new chain rejects ambiguity instead of silently choosing one.
                return Err(Error::Bindings);
            }
        }
        Ok(payload)
    }
}
