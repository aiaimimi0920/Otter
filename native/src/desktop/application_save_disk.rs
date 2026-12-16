//! Exclusive types for disk-preparation results; new-file and replacement transactions cannot coexist or masquerade as each other.
use crate::desktop::session_asset_root::pin_store::{Batch, Guards};
use crate::{
    session_file_replace::{Failure, Published, Replacement},
    session_file_write::Staged,
    session_write::Candidate,
};
use std::{io, path::PathBuf, sync::atomic::AtomicBool};
pub enum Destination {
    New(PathBuf),
    Replace(PathBuf, crate::session_source::Source),
}
pub enum Disk {
    New(Staged),
    Replace(Replacement),
    Layered { disk: Box<Disk>, pins: Guards },
}
impl Destination {
    pub(super) fn prepare(
        mut self,
        candidate: &Candidate,
        resources: Batch,
        cancel: &AtomicBool,
    ) -> io::Result<Disk> {
        let path = match &mut self {
            Self::New(path) | Self::Replace(path, _) => path,
        };
        if !resources.is_empty() {
            let invalid = || {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Invalid layered session destination",
                )
            };
            let parent = path
                .parent()
                .filter(|dir| dir.is_absolute())
                .ok_or_else(invalid)?;
            *path = parent
                .canonicalize()?
                .join(path.file_name().ok_or_else(invalid)?);
        }
        let pins = resources.publish(path, cancel)?;
        let disk = match self {
            Self::New(path) => Staged::prepare(&path, candidate, cancel).map(Disk::New),
            Self::Replace(path, expected) => {
                Replacement::prepare(&path, &expected, candidate, cancel).map(Disk::Replace)
            }
        }?;
        Ok(match pins {
            Some(pins) => Disk::Layered {
                disk: Box::new(disk),
                pins,
            },
            None => disk,
        })
    }
}
impl Disk {
    pub fn is_for(&self, candidate: &Candidate) -> bool {
        match self {
            Self::New(staged) => staged.is_for(candidate),
            Self::Replace(staged) => staged.is_for(candidate),
            Self::Layered { disk, .. } => disk.is_for(candidate),
        }
    }
    pub fn commit(self, cancel: &AtomicBool) -> Result<Published, Failure> {
        self.commit_with_pins(cancel)
            .map(|(published, _)| published)
    }
    pub fn commit_with_pins(
        self,
        cancel: &AtomicBool,
    ) -> Result<(Published, std::collections::HashSet<String>), Failure> {
        match self {
            Self::New(staged) => staged
                .commit_new(cancel)
                .map(|destination| {
                    (
                        Published {
                            destination,
                            retained_recovery: None,
                        },
                        std::collections::HashSet::new(),
                    )
                })
                .map_err(|error| Failure {
                    error,
                    recovery: None,
                    restore_error: None,
                }),
            Self::Replace(staged) => staged
                .commit(cancel)
                .map(|published| (published, std::collections::HashSet::new())),
            Self::Layered { disk, mut pins } => {
                let result = disk.commit(cancel);
                let active = if result.is_ok() {
                    pins.mark_committed()
                } else {
                    std::collections::HashSet::new()
                };
                drop(pins);
                result.map(|published| (published, active))
            }
        }
    }
}
