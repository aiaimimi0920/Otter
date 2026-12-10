//! Stage the admitted original under the disk-cache policy without buffering its encoded bytes.
use super::{admit_staging_total, check, full, receipt, Prepared};
use crate::{cache_policy::Policy, session_file_write::Staged};
use otter_media::anim_sequence::Original;
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// The preference may disable the soft quota, but receipt verification still
/// needs a bounded worst-case disk operation. This is not a playback limit.
pub(super) const MAX_BYTES: u64 = 16 << 30;

pub(crate) fn stage(
    profile: &Path,
    stem: &str,
    original: Original,
    cancel: &AtomicBool,
    policy: Policy,
) -> io::Result<Prepared> {
    check(cancel)?;
    let bytes = original.len();
    if stem.len() > crate::file_naming::MAX_CONTEXT_BYTES || bytes > MAX_BYTES {
        return Err(full());
    }
    let extension = original.format().extension();
    let (directory, lock) =
        admit_staging_total(profile, bytes + receipt::MAX_BYTES as u64, cancel, policy)?;
    let mut digest = None;
    let staged = Staged::prepare_stream(
        &directory.join(format!("pending.{extension}")),
        cancel,
        |out, cancel| {
            digest = Some(original.write_to(out, &|| cancel.load(Ordering::Acquire))?);
            Ok(())
        },
    )?;
    let receipt = receipt::Draft::from_digest(bytes, digest.expect("successful streaming write"))?;
    Ok(Prepared {
        staged,
        stem: stem.into(),
        extension,
        receipt,
        _lock: lock,
    })
}
