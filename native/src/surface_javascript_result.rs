//! Explicit local Art result requests; not previews or emits, and no URLs, file paths, or script-declared host identities.
use super::{encode, invalid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, io};

pub(crate) const PROTOCOL: &str = "otter.art.result.v1";
const MAX_BYTES: usize = 64 * 1024;
const MAX_PORTS: usize = 128;

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Output {
    Value {
        value: Value,
    },
    Canvas {
        #[serde(rename = "nodeId")]
        node_id: String,
    },
}
impl<'de> Deserialize<'de> for Output {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OutputVisitor;
        impl<'de> serde::de::Visitor<'de> for OutputVisitor {
            type Value = Output;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("tagged Output")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use serde::de::Error as _;
                let mut kind: Option<std::borrow::Cow<'de, str>> = None;
                let mut value: Option<Value> = None;
                let mut node_id: Option<String> = None;
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "kind" => {
                            if kind.replace(map.next_value()?).is_some() {
                                return Err(A::Error::duplicate_field("kind"));
                            }
                        }
                        "value" => {
                            if value.replace(map.next_value::<Value>()?).is_some() {
                                return Err(A::Error::duplicate_field("value"));
                            }
                        }
                        "nodeId" => {
                            if node_id.replace(map.next_value()?).is_some() {
                                return Err(A::Error::duplicate_field("nodeId"));
                            }
                        }
                        other => {
                            return Err(A::Error::unknown_field(
                                other,
                                &["kind", "value", "nodeId"],
                            ))
                        }
                    }
                }
                let kind = kind.ok_or_else(|| A::Error::missing_field("kind"))?;
                match kind.as_ref() {
                    "value" => {
                        if node_id.is_some() {
                            return Err(A::Error::unknown_field("nodeId", &["kind", "value"]));
                        }
                        Ok(Output::Value {
                            value: value.ok_or_else(|| A::Error::missing_field("value"))?,
                        })
                    }
                    "canvas" => {
                        if value.is_some() {
                            return Err(A::Error::unknown_field("value", &["kind", "nodeId"]));
                        }
                        Ok(Output::Canvas {
                            node_id: node_id.ok_or_else(|| A::Error::missing_field("nodeId"))?,
                        })
                    }
                    other => Err(A::Error::unknown_variant(other, &["value", "canvas"])),
                }
            }
        }
        deserializer.deserialize_map(OutputVisitor)
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    pub protocol_version: String,
    pub outputs: BTreeMap<String, Output>,
}
otter_core::impl_json_object! {
    for Request (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "outputs" => outputs: BTreeMap<String, Output> [with ports],
    }
}
fn ports<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Output>, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = BTreeMap<String, Output>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("bounded unique result ports")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                if result.len() >= MAX_PORTS || !identifier(&name) || result.contains_key(&name) {
                    return Err(serde::de::Error::custom("invalid result port"));
                }
                result.insert(name, map.next_value()?);
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Visitor)
}
fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_:-".contains(&byte))
}
impl Request {
    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.protocol_version != PROTOCOL
            || self.outputs.len() > MAX_PORTS
            || encode(self)?.len() > MAX_BYTES
        {
            return Err(invalid());
        }
        for (name, output) in &self.outputs {
            if !identifier(name)
                || matches!(output, Output::Canvas { node_id } if !identifier(node_id))
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
    /// Share pixel leases only within the same verified frame; validate all references first and never deliver a partial port set on failure.
    pub(crate) fn resolve(
        self,
        images: &BTreeMap<String, crate::image_decode::Image>,
    ) -> io::Result<Resolved> {
        self.validate()?;
        let mut outputs = BTreeMap::new();
        for (name, value) in self.outputs {
            let output = match value {
                Output::Value { value } => ResolvedOutput::Value(value),
                Output::Canvas { node_id } => {
                    ResolvedOutput::Image(images.get(&node_id).ok_or_else(invalid)?.clone())
                }
            };
            outputs.insert(name, output);
        }
        Ok(Resolved { outputs })
    }
}
pub(crate) enum ResolvedOutput {
    Value(Value),
    Image(crate::image_decode::Image),
}
pub(crate) struct Resolved {
    pub outputs: BTreeMap<String, ResolvedOutput>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_result_keeps_empty_and_null_without_host_identity() {
        for outputs in [
            serde_json::json!({}),
            serde_json::json!({"value":{"kind":"value","value":null}}),
        ] {
            let raw = serde_json::json!({"protocolVersion":PROTOCOL,"outputs":outputs});
            let request: Request = serde_json::from_value(raw.clone()).unwrap();
            request.validate().unwrap();
            assert_eq!(serde_json::to_value(request).unwrap(), raw);
        }
        let forged =
            serde_json::json!({"protocolVersion":PROTOCOL,"outputs":{},"workspaceId":"other"});
        assert!(serde_json::from_value::<Request>(forged).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"protocolVersion":"otter.art.result.v1","outputs":{"x":{"kind":"value","value":1},"x":{"kind":"value","value":2}}}"#).is_err());
    }
    #[test]
    fn result_rejects_unknown_version_resource_reference_and_limits() {
        let mut request = Request {
            protocol_version: PROTOCOL.into(),
            outputs: BTreeMap::new(),
        };
        request.protocol_version = "loom.surface.v1".into();
        assert!(request.validate().is_err());
        request.protocol_version = PROTOCOL.into();
        request.outputs.insert(
            "image".into(),
            Output::Canvas {
                node_id: "C:/private.png".into(),
            },
        );
        assert!(request.validate().is_err());
        request.outputs.insert(
            "image".into(),
            Output::Canvas {
                node_id: "canvas:result".into(),
            },
        );
        request.validate().unwrap();
        request.outputs.insert(
            "large".into(),
            Output::Value {
                value: "x".repeat(MAX_BYTES).into(),
            },
        );
        assert!(request.validate().is_err());
        request.outputs = (0..=MAX_PORTS)
            .map(|i| (format!("port{i}"), Output::Value { value: Value::Null }))
            .collect();
        assert!(request.validate().is_err());
        let remote = serde_json::json!({"protocolVersion":PROTOCOL,"outputs":{"image":{"kind":"resource","url":"https://example/image"}}});
        assert!(serde_json::from_value::<Request>(remote).is_err());
    }
}
