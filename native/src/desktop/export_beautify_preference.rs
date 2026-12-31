//! Global watermark policy reader. Export drafts have no settings write authority.
use super::{Choice, Mark};
use crate::desktop::export_job::Outcome;
use crate::ui_text::text;
use std::{path::Path, sync::atomic::AtomicBool};

const FILE: &str = "static-export-policy.json";
struct Styles {
    watermark: bool,
    template: Option<Mark>,
}
otter_core::impl_json_object! {
    for Styles (deny_unknown) {
        def "watermark" => watermark: bool,
        def "template" => template: Option<Mark>,
    }
}
pub(in crate::desktop) struct Preference {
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
        let Some(root) = root else {
            return Self::decode(None);
        };
        crate::profile_directory::validate(root).map_err(|e| e.to_string())?;
        let bytes = match std::fs::symlink_metadata(root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::decode(None),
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::decode(None),
            Err(e) => return Err(e.to_string()),
        };
        Self::decode(Some(&bytes))
    }

    pub(in crate::desktop) fn decode(bytes: Option<&[u8]>) -> Result<Self, String> {
        let mut state = Self {
            mark: Mark::default(),
        };
        let Some(bytes) = bytes else { return Ok(state) };
        let styles: Styles = crate::json_utf8::from_slice(bytes).map_err(|e| e.to_string())?;
        if let Some(mark) = styles.template {
            if !mark.valid() {
                return Err(text("watermark-invalid").into());
            }
            state.mark = mark;
        }
        state.mark.enabled = styles.watermark;
        Ok(state)
    }
}

impl Choice {
    pub(in crate::desktop::export_job) fn commit(self) -> Result<Outcome, String> {
        let stop = AtomicBool::new(false);
        if let Some(page) = self.split {
            let image = self.draft.flatten_png(&stop).map_err(|e| e.to_string())?;
            let first = super::split::write_pages(&self.path, &image, page, &stop)?;
            return Ok(Outcome::Published(first, (image.width, image.height), true));
        }
        let mut extent = (0, 0);
        let bytes = self
            .draft
            .encode_measured(&stop, &mut extent)
            .map_err(|e| e.to_string())?;
        if let Some(replace) = self.replace {
            if let warning @ Outcome::Warning(_) = replace.publish(&self.path, &bytes, &stop)? {
                return Ok(warning);
            }
        } else {
            crate::session_file_write::Staged::prepare_bytes(&self.path, bytes, &stop)
                .and_then(|s| s.commit_new(&stop))
                .map_err(|e| e.to_string())?;
        }
        Ok(Outcome::Published(self.path, extent, false))
    }
}
