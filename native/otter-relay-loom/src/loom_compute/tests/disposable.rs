//! Explicit, in-memory selection for the dedicated libtest only. Never read or publish consent.
use super::{invalid, open, shared_directories, Grant};
use std::{env, fs, io, path::Path};

pub(in crate::loom_compute) fn select(profile: &Path, projects: &Path) -> io::Result<Grant> {
    let build = projects.join("build");
    let choice = env::var_os("OTTER_JOINT_DISPOSABLE_PROJECT").ok_or_else(invalid)?;
    if Path::new(&choice) != build || profile.parent() != projects.parent() {
        return Err(invalid());
    }
    let pins = shared_directories(&build)?;
    let mut entries = fs::read_dir(projects)?;
    if entries.next().transpose()?.ok_or_else(invalid)?.path() != build || entries.next().is_some()
    {
        return Err(invalid());
    }
    let (mut grant, _) = open(profile, projects.to_owned(), None)?;
    std::sync::Arc::get_mut(&mut grant._pins)
        .ok_or_else(invalid)?
        .extend(pins);
    Ok(grant)
}
