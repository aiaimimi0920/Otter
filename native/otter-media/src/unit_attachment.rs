//! Validated single-attachment values; host visibility and summaries are outside invocation and cannot bypass boundaries through Deserialize.
use crate::loom_extension_snapshot::{text, MAX_INTEGER};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use std::sync::Arc;
pub const PAYLOAD_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Wire,
    Limit,
}
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum ResourceKind {
    File,
    SharedImage,
    SharedMemory,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Resource {
    resource_id: String,
    kind: ResourceKind,
    digest: String,
    byte_length: u64,
    lease_id: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    attachment_id: String,
    type_id: String,
    schema_version: String,
    revision: u64,
    plugin_id: String,
    plugin_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renderer_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload: Option<Value>,
    #[serde(default)]
    resource_refs: Vec<Resource>,
}
fn take_string(fields: &mut Map<String, Value>, key: &str) -> Result<String, Error> {
    match fields.remove(key) {
        Some(Value::String(s)) => Ok(s),
        _ => Err(Error::Wire),
    }
}
fn parse_resource(value: Value) -> Result<Resource, Error> {
    let Value::Object(mut obj) = value else {
        return Err(Error::Wire);
    };
    let resource_id = take_string(&mut obj, "resourceId")?;
    let kind = match obj.get("kind").and_then(Value::as_str) {
        Some("file") => ResourceKind::File,
        Some("shared_image") => ResourceKind::SharedImage,
        Some("shared_memory") => ResourceKind::SharedMemory,
        _ => return Err(Error::Wire),
    };
    let digest = take_string(&mut obj, "digest")?;
    let byte_length = obj
        .get("byteLength")
        .and_then(Value::as_u64)
        .ok_or(Error::Wire)?;
    let lease_id = take_string(&mut obj, "leaseId")?;
    Ok(Resource {
        resource_id,
        kind,
        digest,
        byte_length,
        lease_id,
    })
}
pub fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
#[derive(Clone)]
pub struct Attachment(Arc<Data>);
impl Serialize for Attachment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}
impl Attachment {
    pub fn parse(value: Value) -> Result<Self, Error> {
        let Value::Object(mut fields) = value else {
            return Err(Error::Wire);
        };
        Self::take_from_object(&mut fields)
    }
    pub(crate) fn take_from_object(fields: &mut Map<String, Value>) -> Result<Self, Error> {
        let attachment_id = take_string(fields, "attachmentId")?;
        let type_id = take_string(fields, "typeId")?;
        let schema_version = take_string(fields, "schemaVersion")?;
        let revision = fields
            .remove("revision")
            .and_then(|v| v.as_u64())
            .ok_or(Error::Wire)?;
        let plugin_id = take_string(fields, "pluginId")?;
        let plugin_version = take_string(fields, "pluginVersion")?;
        let renderer_id = match fields.remove("rendererId") {
            None => None,
            Some(Value::String(s)) => Some(s),
            Some(_) => return Err(Error::Wire),
        };
        let payload = fields.remove("payload");
        let resource_refs = match fields.remove("resourceRefs") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                if items.len() > 16 {
                    return Err(Error::Wire);
                }
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(parse_resource(item)?);
                }
                out
            }
            Some(_) => return Err(Error::Wire),
        };
        let result = Data {
            attachment_id,
            type_id,
            schema_version,
            revision,
            plugin_id,
            plugin_version,
            renderer_id,
            payload,
            resource_refs,
        };
        if !text(&result.attachment_id, 384)
            || !text(&result.type_id, 384)
            || !text(&result.schema_version, 64)
            || !text(&result.plugin_id, 384)
            || !text(&result.plugin_version, 128)
            || result.revision > MAX_INTEGER
            || !result
                .attachment_id
                .starts_with(&format!("{}.", result.plugin_id))
            || result.renderer_id.as_ref().is_some_and(|id| !text(id, 384))
        {
            return Err(Error::Wire);
        }
        if result.payload.is_none() && result.resource_refs.is_empty() {
            return Err(Error::Wire);
        }
        if let Some(payload) = &result.payload {
            crate::unit_attachment_json::bounded(payload, PAYLOAD_BYTES)
                .map_err(|_| Error::Limit)?;
        }
        for resource in &result.resource_refs {
            if !valid_digest(&resource.digest)
                || resource.resource_id != format!("sha256:{}", resource.digest)
                || !text(&resource.lease_id, 384)
                || resource.byte_length > 64 * 1024 * 1024
            {
                return Err(Error::Wire);
            }
        }
        Ok(Self(Arc::new(result)))
    }
    pub fn id(&self) -> &str {
        &self.0.attachment_id
    }
    pub fn type_id(&self) -> &str {
        &self.0.type_id
    }
    pub fn schema(&self) -> &str {
        &self.0.schema_version
    }
    pub fn revision(&self) -> u64 {
        self.0.revision
    }
    pub fn plugin(&self) -> &str {
        &self.0.plugin_id
    }
    pub fn plugin_version(&self) -> &str {
        &self.0.plugin_version
    }
    pub fn renderer(&self) -> Option<&str> {
        self.0.renderer_id.as_deref()
    }
    pub fn payload(&self) -> Option<&Value> {
        self.0.payload.as_ref()
    }
}
