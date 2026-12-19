//! Surface output-descriptor parsing; resource IDs do not authorize downloads, and stream IDs do not authorize subscriptions.
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
pub const MAX_PORTS: usize = 64;
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
#[derive(Debug)]
pub struct Port<'a> {
    pub id: String,
    pub value: Value<'a>,
}
#[derive(Debug)]
pub enum Value<'a> {
    Value { value: &'a RawValue },
    Resource { resource: Resource<'a> },
    Stream { stream: Stream<'a> },
}
struct Wire<'a> {
    kind: Cow<'a, str>,
    value: Option<&'a RawValue>,
    resource: Option<Resource<'a>>,
    stream: Option<Stream<'a>>,
}
otter_core::impl_json_object! {
    for Wire<'a> (allow_unknown) {
        req "kind" => kind: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        def "value" => value: Option<&'a RawValue> [with present_raw],
        def "resource" => resource: Option<Resource<'a>>,
        def "stream" => stream: Option<Stream<'a>>,
    }
}
fn present_raw<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(decoder).map(Some)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    Image,
    Audio,
    Video,
    File,
    Binary,
}
otter_core::impl_json_enum! {
    for ResourceKind {
        "image" => Image,
        "audio" => Audio,
        "video" => Video,
        "file" => File,
        "binary" => Binary,
    }
}
#[derive(Debug)]
pub struct Resource<'a> {
    pub resource_id: Cow<'a, str>,
    pub kind: ResourceKind,
    pub mime: Cow<'a, str>,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}
otter_core::impl_json_object! {
    for Resource<'a> (allow_unknown) {
        req "resourceId" => resource_id: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "kind" => kind: ResourceKind,
        req "mime" => mime: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "size" => size: u64,
        def "width" => width: Option<u32>,
        def "height" => height: Option<u32>,
    }
}
#[derive(Debug)]
pub struct Stream<'a> {
    pub stream_id: Cow<'a, str>,
    pub item_type: Cow<'a, str>,
    pub mime: Option<Cow<'a, str>>,
    pub sequence: u64,
}
otter_core::impl_json_object! {
    for Stream<'a> (allow_unknown) {
        req "streamId" => stream_id: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "itemType" => item_type: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        def "mime" => mime: Option<Cow<'a, str>> [seed otter_core::json_obj::BorrowOptCow::new()],
        req "sequence" => sequence: u64,
    }
}
impl Value<'_> {
    fn valid(&self) -> bool {
        match self {
            Self::Value { .. } => true,
            Self::Resource { resource } => {
                let hash = resource.resource_id.strip_prefix("sha256:");
                hash.is_some_and(|hash| {
                    hash.len() == 64
                        && hash
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                }) && resource.mime.len() <= 128
                    && resource.size <= MAX_SAFE_INTEGER
                    && resource.width.is_none_or(|v| (1..=16384).contains(&v))
                    && resource.height.is_none_or(|v| (1..=16384).contains(&v))
            }
            Self::Stream { stream } => {
                crate::live_relay_viewer_identity::identifier(&stream.stream_id)
                    && stream.item_type.len() <= 160
                    && stream.mime.as_ref().is_none_or(|mime| mime.len() <= 128)
                    && stream.sequence <= MAX_SAFE_INTEGER
            }
        }
    }
}
/// Commit or the caller owns original content; borrow large value JSON and allocate at most 64 port descriptors.
pub fn parse(raw: &RawValue) -> Result<Vec<Port<'_>>, crate::surface_result_commit::Error> {
    use crate::surface_result_commit::{Error, MAX_BYTES};
    if raw.get().len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    struct Ports;
    impl<'de> serde::de::Visitor<'de> for Ports {
        type Value = Vec<Port<'de>>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("bounded typed Surface outputs")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut ports: Vec<Port<'de>> = Vec::new();
            while let Some(id) = map.next_key::<String>()? {
                if ports.len() == MAX_PORTS
                    || !crate::live_relay_viewer_identity::identifier(&id)
                    || ports.iter().any(|port| port.id == id)
                {
                    return Err(serde::de::Error::custom("Invalid Surface output keys"));
                }
                // Parse separately from borrowed original content to avoid payload copies through internally-tagged enums' intermediate Value.
                let raw = map.next_value::<&RawValue>()?;
                let wire: Wire<'de> =
                    serde_json::from_str(raw.get()).map_err(serde::de::Error::custom)?;
                let value = match wire.kind.as_ref() {
                    "value" => wire.value.map(|value| Value::Value { value }),
                    "resource" => wire.resource.map(|resource| Value::Resource { resource }),
                    "stream" => wire.stream.map(|stream| Value::Stream { stream }),
                    _ => None,
                }
                .ok_or_else(|| serde::de::Error::custom("Missing Surface output value"))?;
                if !value.valid() {
                    return Err(serde::de::Error::custom(
                        "Invalid Surface output descriptor",
                    ));
                }
                ports.push(Port { id, value });
            }
            Ok(ports)
        }
    }
    let mut decoder = serde_json::Deserializer::from_str(raw.get());
    serde::Deserializer::deserialize_map(&mut decoder, Ports).map_err(|_| Error::Protocol)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "surface_result_ports_tests.rs"]
mod tests;
