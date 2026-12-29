//! Delete frozen records by exact identity; no image parsing, active-window/other-library changes, or revision advancement.
use super::{candidate, Kind};
use crate::session_write::Candidate;
use serde::{ser::SerializeMap, Serialize, Serializer};
use serde_json::value::RawValue;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};
struct Updated<'a> {
    root: BTreeMap<String, Cow<'a, RawValue>>,
    key: &'static str,
    entries: Vec<&'a RawValue>,
}
impl Serialize for Updated<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.root.len()))?;
        for (key, value) in &self.root {
            if key == self.key {
                map.serialize_entry(key, &self.entries)?;
            } else {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}
// Removal, clearing and pruning only replace an existing array in place.
// Insertion has different field-order and root-capacity rules.
pub(super) fn encode_existing<'a>(
    original: &'a [u8],
    kind: Kind,
    entries: Vec<&'a RawValue>,
    cancel: &AtomicBool,
    context: &'static str,
) -> Result<crate::pixels::Pixels, String> {
    let root =
        candidate::fields(std::str::from_utf8(original).map_err(|error| error.to_string())?)?;
    let key = match kind {
        Kind::RecycleBin => "recycleBin",
        Kind::ReferenceLibrary => "referenceLibrary",
    };
    crate::session_write::encode_bounded(&Updated { root, key, entries }, cancel)
        .map_err(|error| format!("{context} encoding: {error:?}"))
}
pub fn prepare(
    original: &[u8],
    kind: Kind,
    entry_id: &str,
    cancel: &AtomicBool,
) -> Result<Candidate, String> {
    prepare_many(original, kind, &[entry_id], cancel)
}

/// One selection produces one candidate against the exact observed session. A
/// missing or duplicate identity invalidates the batch before publishing bytes.
pub fn prepare_many(
    original: &[u8],
    kind: Kind,
    entry_ids: &[impl AsRef<str>],
    cancel: &AtomicBool,
) -> Result<Candidate, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Frozen removal cancelled".into());
    }
    if !(1..=super::MAX_ENTRIES).contains(&entry_ids.len()) {
        return Err("Invalid frozen selection size".into());
    }
    let mut ids = std::collections::HashSet::with_capacity(entry_ids.len());
    if entry_ids
        .iter()
        .map(AsRef::as_ref)
        .any(|id| crate::workspace_id::UnitId::parse(id).is_none() || !ids.insert(id))
    {
        return Err("Invalid frozen entry identity".into());
    }
    let revision = source_revision(original)?;
    let library = super::decode(original, kind)?;
    let entries = library
        .entries()
        .iter()
        .filter(|entry| !ids.remove(entry.entry_id.as_ref()))
        .map(|entry| entry.original)
        .collect();
    if !ids.is_empty() {
        return Err("Frozen entry no longer exists".into());
    }
    let bytes = encode_existing(original, kind, entries, cancel, "Frozen removal")?;
    crate::session_document::decode(&bytes)
        .map_err(|error| format!("Invalid frozen removal: {error:?}"))?;
    super::decode(&bytes, kind)?;
    Ok(Candidate {
        bytes,
        expected_revision: revision,
        revision,
    })
}

/// Explicit clearing changes only the selected library's source content; no image-file deletion or changes to other libraries/active windows.
pub fn clear(
    original: &[u8],
    kind: Kind,
    cancel: &AtomicBool,
) -> Result<Option<Candidate>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Frozen clear cancelled".into());
    }
    let revision = source_revision(original)?;
    let library = super::decode(original, kind)?;
    if library.entries().is_empty() {
        // Missing or already empty libraries publish no bytes, preserving even leading/trailing whitespace in imported source content.
        return Ok(None);
    }
    let bytes = encode_existing(original, kind, Vec::new(), cancel, "Frozen clear")?;
    crate::session_document::decode(&bytes)
        .map_err(|error| format!("Invalid frozen clear: {error:?}"))?;
    Ok(Some(Candidate {
        bytes,
        expected_revision: revision,
        revision,
    }))
}

fn source_revision(original: &[u8]) -> Result<u64, String> {
    crate::session_document::decode(original)
        .map(|document| document.revision)
        .map_err(|error| format!("Invalid frozen source: {error:?}"))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_library_remove_tests.rs"]
mod tests;
