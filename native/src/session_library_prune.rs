//! Background pruning of existing recycle bins; mutate only recycling arrays, preserving unknown entry values/other libraries/active windows/revision.
use super::{recycle, recycle::policy::Policy, remove, Kind};
use crate::session_write::Candidate;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn prepare(
    original: &[u8],
    policy: Policy,
    now_ms: i64,
    cancel: &AtomicBool,
) -> Result<Option<Candidate>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Recycle pruning cancelled".into());
    }
    let policy = policy.validate()?;
    let revision = crate::session_document::decode(original)
        .map_err(|error| format!("Invalid prune source: {error:?}"))?
        .revision;
    let library = super::decode(original, Kind::RecycleBin)?;
    if policy.recycle_bin_retention_days == 0
        && (policy.recycle_bin_max_entries == 0
            || library.entries().len() <= policy.recycle_bin_max_entries)
    {
        return Ok(None);
    }
    let retained = recycle::retained(library.entries(), policy, now_ms, false);
    if retained.len() == library.entries().len() {
        return Ok(None);
    }
    let bytes = remove::encode_existing(
        original,
        Kind::RecycleBin,
        retained,
        cancel,
        "Recycle prune",
    )?;
    super::decode(&bytes, Kind::RecycleBin)?;
    Ok(Some(Candidate {
        bytes,
        expected_revision: revision,
        revision,
    }))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_library_prune_tests.rs"]
mod tests;
