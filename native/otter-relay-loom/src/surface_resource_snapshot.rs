//! Immutable resource snapshots for the current presentation scene; same-attachment lifecycle advancement is allowed, but device/generation/scene changes are not.
use crate::surface_live_binding::Binding;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Identity,
    Limit,
}
#[cfg(windows)]
use crate::live_relay_http::MountedSurface;
use serde_json::value::RawValue;
pub struct ResourceSnapshot {
    raw: Box<RawValue>,
    binding: Binding,
    revision: u64,
}
impl std::fmt::Debug for ResourceSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceSnapshot")
            .field("revision", &self.revision)
            .field("bytes", &self.raw.get().len())
            .finish_non_exhaustive()
    }
}
impl ResourceSnapshot {
    /// Validate only snapshot identity and size, not source-read permission; callers must still check authorization and full convergence.
    pub fn new(raw: &RawValue, binding: &Binding, revision: u64) -> Result<Self, Error> {
        if raw.get().len() > crate::surface_scene::MAX_BYTES {
            return Err(Error::Limit);
        }
        struct Header {
            protocol_version: String,
            instance_id: String,
            attachment_id: String,
            revision: u64,
        }
        otter_core::impl_json_object! {
            for Header (allow_unknown) {
                req "protocolVersion" => protocol_version: String,
                req "instanceId" => instance_id: String,
                req "attachmentId" => attachment_id: String,
                req "revision" => revision: u64,
            }
        }
        let header: Header = serde_json::from_str(raw.get()).map_err(|_| Error::Input)?;
        if revision == 0
            || header.revision != revision
            || header.protocol_version != "loom.surface.v1"
            || header.instance_id != binding.instance()
            || header.attachment_id != binding.attachment()
        {
            return Err(Error::Identity);
        }
        Ok(Self {
            raw: raw.to_owned(),
            binding: binding.clone(),
            revision,
        })
    }
    pub fn validate(&self, current: &Binding, revision: u64) -> Result<(), Error> {
        let old = &self.binding;
        if revision != self.revision
            || current.origin() != old.origin()
            || current.device() != old.device()
            || current.node() != old.node()
            || current.instance() != old.instance()
            || current.attachment() != old.attachment()
            || current.generation() != old.generation()
            || current.lifecycle_revision() < old.lifecycle_revision()
        {
            return Err(Error::Identity);
        }
        Ok(())
    }
    #[cfg(windows)]
    pub fn mount(&self, current: &Binding, revision: u64) -> Result<MountedSurface, Error> {
        self.validate(current, revision)?;
        Ok(MountedSurface {
            binding: current.clone(),
            snapshot: self.raw.clone(),
        })
    }
    #[cfg(all(windows, any(test, feature = "test-support")))]
    pub fn empty_for_test(binding: &Binding, revision: u64) -> Self {
        let raw = serde_json::value::to_raw_value(&serde_json::json!({
            "protocolVersion":"loom.surface.v1","instanceId":binding.instance(),
            "attachmentId":binding.attachment(),"revision":revision,"resourceLeases":[]
        }))
        .unwrap();
        Self::new(&raw, binding, revision).unwrap()
    }
}
#[cfg(any(test, feature = "test-support"))]
#[path = "surface_resource_snapshot_tests.rs"]
pub mod tests;
