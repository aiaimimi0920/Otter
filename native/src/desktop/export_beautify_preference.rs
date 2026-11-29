//! A dialog borrows one profile baseline. Only a successfully committed image
//! can advance that baseline; competing windows never overwrite newer choices.
use super::{beautify::Controls, Choice, Mark};
use crate::ui_text::text;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

const FILE: &str = "beautify-style-v1.json";
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Styles {
    controls: Controls,
    mark: Mark,
}
pub(in crate::desktop::export_job) struct Preference {
    root: Option<PathBuf>,
    before: Option<Vec<u8>>,
    pub(super) controls: Controls,
    pub(super) mark: Mark,
}

impl Preference {
    pub fn current() -> Result<Self, String> {
        let root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
        let local = std::env::var_os("LOCALAPPDATA");
        let selection =
            crate::settings_profile::select(None, root.as_deref(), local.as_deref(), false)?;
        Self::load(selection.as_ref().and_then(|s| s.path.parent()))
    }

    pub fn load(root: Option<&Path>) -> Result<Self, String> {
        let mut state = Self {
            root: root.map(Path::to_owned),
            before: None,
            controls: Controls::default(),
            mark: Mark::default(),
        };
        let Some(root) = root else { return Ok(state) };
        crate::profile_directory::validate(root).map_err(|e| e.to_string())?;
        let bytes = match std::fs::symlink_metadata(root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(state),
            Err(e) => return Err(e.to_string()),
            Ok(_) => {
                let _pins = crate::profile_directory::pin(root).map_err(|e| e.to_string())?;
                crate::desktop::session_job::file::read_limited(
                    &root.join(FILE),
                    &AtomicBool::new(false),
                    4096,
                )
            }
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(state),
            Err(e) => return Err(e.to_string()),
        };
        let styles = serde_json::from_slice::<Styles>(&bytes)
            .or_else(|_| {
                serde_json::from_slice::<Controls>(&bytes).map(|controls| Styles {
                    controls,
                    mark: Mark::default(),
                })
            })
            .ok()
            .filter(|s| s.controls.valid() && s.mark.valid())
            .ok_or_else(|| text("beautify-preference-invalid").to_owned())?;
        state.controls = styles.controls;
        state.mark = styles.mark;
        state.before = Some(bytes);
        Ok(state)
    }

    fn save(self, controls: Controls, mark: Mark, stop: &AtomicBool) -> Result<(), String> {
        let Some(root) = self.root else { return Ok(()) };
        if self.controls == controls && self.mark == mark {
            return Ok(());
        }
        let _pins = crate::profile_directory::pin(&root).map_err(|e| e.to_string())?;
        let path = root.join(FILE);
        let bytes = serde_json::to_vec(&Styles { controls, mark }).map_err(|e| e.to_string())?;
        let lease =
            crate::pixels::reserve(bytes.capacity()).ok_or("Style byte budget exhausted")?;
        let bytes = crate::pixels::Pixels::from_reserved(bytes, lease);
        if let Some(before) = self.before {
            crate::session_file_replace::Replacement::prepare_bytes(&path, &before, bytes, stop)
                .map_err(|e| e.to_string())?
                .commit(stop)
                .map_err(|_| text("beautify-preference-conflict").to_owned())?;
        } else {
            crate::session_file_write::Staged::prepare_bytes(&path, bytes, stop)
                .and_then(|s| s.commit_new(stop))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl Choice {
    pub(in crate::desktop::export_job) fn commit(
        self,
        preference: Preference,
    ) -> Result<(), String> {
        let stop = AtomicBool::new(false);
        if let Some(page) = self.split {
            super::split::write_pages(&self.path, self.bytes, page, &stop)?;
        } else {
            crate::session_file_write::Staged::prepare_bytes(&self.path, self.bytes, &stop)
                .and_then(|s| s.commit_new(&stop))
                .map_err(|e| e.to_string())?;
        }
        preference
            .save(self.controls, self.mark, &stop)
            .map_err(|error| {
                crate::ui_text::format(
                    "beautify-preference-after-export",
                    &[("error", error.into())],
                )
            })
    }
}
