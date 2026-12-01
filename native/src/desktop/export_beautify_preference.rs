//! Global watermark policy only. Export drafts have no settings write authority.
use super::{Choice, Mark};
use crate::ui_text::text;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

const FILE: &str = "static-export-policy.json";
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Styles {
    #[serde(default)]
    watermark: bool,
    #[serde(default)]
    template: Option<Mark>,
}
pub(in crate::desktop) struct Preference {
    root: Option<PathBuf>,
    before: Option<Vec<u8>>,
    pub(in crate::desktop) mark: Mark,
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
        let styles: Styles = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if let Some(mark) = styles.template {
            if !mark.valid() {
                return Err(text("watermark-invalid").into());
            }
            state.mark = mark;
        }
        state.mark.enabled = styles.watermark;
        state.before = Some(bytes);
        Ok(state)
    }

    pub fn set_global(self, watermark: bool) -> Result<(), String> {
        if self.mark.enabled == watermark {
            return Ok(());
        }
        self.store(watermark, self.mark.clone())
    }
    pub(super) fn save_template(&self, template: &Mark) -> Result<(), String> {
        if !template.valid() {
            return Err(text("watermark-invalid").into());
        }
        let current = Self::load(self.root.as_deref())?;
        current.store(current.mark.enabled, template.clone())
    }
    fn store(&self, watermark: bool, mut template: Mark) -> Result<(), String> {
        let stop = &AtomicBool::new(false);
        let root = self.root.as_ref().ok_or("Missing native profile")?;
        template.enabled = false;
        let _pins = crate::profile_directory::pin(&root).map_err(|e| e.to_string())?;
        let path = root.join(FILE);
        let bytes = serde_json::to_vec(&Styles {
            watermark,
            template: Some(template),
        })
        .map_err(|e| e.to_string())?;
        let lease =
            crate::pixels::reserve(bytes.capacity()).ok_or("Style byte budget exhausted")?;
        let bytes = crate::pixels::Pixels::from_reserved(bytes, lease);
        if let Some(before) = &self.before {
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
    pub(in crate::desktop::export_job) fn commit(self) -> Result<(), String> {
        let stop = AtomicBool::new(false);
        let bytes = self.draft.encode(&stop).map_err(|e| e.to_string())?;
        if let Some(page) = self.split {
            super::split::write_pages(&self.path, bytes, page, &stop)?;
        } else {
            crate::session_file_write::Staged::prepare_bytes(&self.path, bytes, &stop)
                .and_then(|s| s.commit_new(&stop))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
