//! Local recovery hints, not authorization/server receipts; never construct operable Bindings directly from disk records.
use crate::{
    surface_attach_runtime::Request,
    surface_live_binding::{Binding, Lifecycle},
};
use serde::Serialize;
use std::io;

pub const MAX_BYTES: usize = 64 * 1024;
pub const MAX_RECORDS: usize = 32;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    origin: String,
    device: String,
    node: String,
    art: Option<String>,
    binding: Option<Hint>,
    uncertain: bool,
    in_flight: bool,
}
otter_core::impl_json_object! {
    for Record (deny_unknown) {
        req "origin" => origin: String,
        req "device" => device: String,
        req "node" => node: String,
        def "art" => art: Option<String>,
        def "binding" => binding: Option<Hint>,
        req "uncertain" => uncertain: bool,
        req "inFlight" => in_flight: bool,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Hint {
    instance: String,
    attachment: String,
    generation: u64,
    lifecycle: Option<Lifecycle>,
    revision: Option<u64>,
}
otter_core::impl_json_object! {
    for Hint (deny_unknown) {
        req "instance" => instance: String,
        req "attachment" => attachment: String,
        req "generation" => generation: u64,
        def "lifecycle" => lifecycle: Option<Lifecycle>,
        def "revision" => revision: Option<u64>,
    }
}
struct Envelope {
    version: u32,
    records: Vec<Record>,
}
otter_core::impl_json_object! {
    for Envelope (deny_unknown) {
        req "version" => version: u32,
        req "records" => records: Vec<Record>,
    }
}
impl Record {
    pub fn from_binding(
        binding: &Binding,
        art: Option<&str>,
        uncertain: bool,
        in_flight: bool,
    ) -> Self {
        Self {
            origin: binding.origin().into(),
            device: binding.device().into(),
            node: binding.node().into(),
            art: art.map(Into::into),
            uncertain,
            in_flight,
            binding: Some(Hint {
                instance: binding.instance().into(),
                attachment: binding.attachment().into(),
                generation: binding.generation(),
                lifecycle: Some(binding.lifecycle()),
                revision: Some(binding.lifecycle_revision()),
            }),
        }
    }
    pub fn from_request(origin: &str, device: &str, request: &Request, uncertain: bool) -> Self {
        Self {
            origin: origin.into(),
            device: device.into(),
            node: request.node().into(),
            art: Some(request.art().into()),
            uncertain,
            in_flight: false,
            binding: request.recovery_candidate().map(|candidate| Hint {
                instance: candidate.instance().into(),
                attachment: candidate.attachment().into(),
                generation: candidate.generation(),
                lifecycle: None,
                revision: None,
            }),
        }
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn device(&self) -> &str {
        &self.device
    }
    pub fn node(&self) -> &str {
        &self.node
    }
    pub fn art(&self) -> Option<&str> {
        self.art.as_deref()
    }
    pub fn uncertain(&self) -> bool {
        self.uncertain
    }
    pub fn in_flight(&self) -> bool {
        self.in_flight
    }
    /// Only compare with a confirmed, locally staged terminal record, not a disk hint.
    pub fn supersedes_mount(&self, binding: &Binding) -> bool {
        self.origin == binding.origin()
            && !self.uncertain
            && !self.in_flight
            && self.binding.as_ref().is_some_and(|hint| {
                hint.instance == binding.instance()
                    && hint.attachment == binding.attachment()
                    && matches!(
                        hint.lifecycle,
                        Some(Lifecycle::Inactive | Lifecycle::Disposed)
                    )
                    && hint.revision.is_some_and(|revision| {
                        (hint.generation, revision)
                            >= (binding.generation(), binding.lifecycle_revision())
                    })
            })
    }
    pub fn has_binding(&self) -> bool {
        self.binding.is_some()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_fixture() -> Self {
        Self {
            origin: "https://localhost:1234".into(),
            device: "viewer:test".into(),
            node: "node:test".into(),
            art: Some("art:test".into()),
            binding: Some(Hint {
                instance: "instance:test".into(),
                attachment: "attachment:test".into(),
                generation: 1,
                lifecycle: Some(Lifecycle::Mounted),
                revision: Some(2),
            }),
            uncertain: true,
            in_flight: false,
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_origin(&mut self, origin: String) {
        self.origin = origin;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_clear_binding_revision(&mut self) {
        if let Some(binding) = &mut self.binding {
            binding.revision = None;
        }
    }
    pub fn validate(&self) -> io::Result<()> {
        use crate::live_relay_viewer_identity::identifier;
        if self.origin.len() > 2048
            || crate::device_session_attempt::canonical_origin(&self.origin)
                .ok()
                .as_deref()
                != Some(&self.origin)
            || !identifier(&self.device)
            || !identifier(&self.node)
            || self.art.as_deref().is_some_and(|art| !identifier(art))
            || self.binding.as_ref().is_some_and(|binding| {
                !identifier(&binding.instance)
                    || !identifier(&binding.attachment)
                    || binding.lifecycle.is_some() != binding.revision.is_some()
            })
        {
            return Err(invalid());
        }
        Ok(())
    }
}
pub fn encode(records: &[Record]) -> io::Result<Vec<u8>> {
    if records.len() > MAX_RECORDS {
        return Err(invalid());
    }
    for record in records {
        record.validate()?;
    }
    let bytes = otter_core::json_vec_obj! {
        "version" => 1u32,
        "records" => records,
    }
    .map_err(io::Error::other)?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid());
    }
    Ok(bytes)
}
pub fn decode(bytes: &[u8]) -> io::Result<Vec<Record>> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid());
    }
    let envelope: Envelope = crate::json_utf8::from_slice(bytes).map_err(io::Error::other)?;
    if envelope.version != 1 || envelope.records.len() > MAX_RECORDS {
        return Err(invalid());
    }
    for record in &envelope.records {
        record.validate()?;
    }
    Ok(envelope.records)
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid Surface recovery metadata",
    )
}
