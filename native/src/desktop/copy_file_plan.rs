//! Freeze naming and isolated cache directories on explicit copy; no disk I/O here, with workers staging encoded PNGs.
use super::super::State;
use std::{path::PathBuf, sync::atomic::AtomicBool};
pub(in crate::desktop) struct Plan {
    pub zoom: Option<crate::desktop::export::zoom::Request>,
    pub beautify: Option<crate::desktop::export::source_resolution::beautify::Settings>,
    pub root: PathBuf,
    pub stem: String,
    pub policy: crate::cache_policy::Policy,
    pub original: Option<crate::desktop::pin_anim_extract::Original>,
}
impl Plan {
    pub(super) fn from_state(state: &State) -> Result<Self, String> {
        let filename = crate::desktop::export_naming::suggested_clipboard(state)
            .ok_or("Cannot render clipboard filename")?;
        let stem = filename
            .strip_suffix(".png")
            .ok_or("Invalid clipboard filename")?
            .to_owned();
        let root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
        let local = std::env::var_os("LOCALAPPDATA");
        let selected =
            crate::settings_profile::select(None, root.as_deref(), local.as_deref(), false)
                .map_err(str::to_owned)?
                .ok_or("Missing native clipboard profile")?;
        Ok(Self {
            zoom: None,
            beautify: None,
            root: selected
                .path
                .parent()
                .ok_or("Missing native clipboard directory")?
                .to_path_buf(),
            stem,
            policy: state.cache_policy.get(),
            original: None,
        })
    }
    pub(super) fn stage(
        self,
        png: crate::pixels::Pixels,
        cancel: &AtomicBool,
    ) -> Result<crate::clipboard_cache::Prepared, String> {
        if let Some(original) = self.original {
            crate::clipboard_cache::stage_animation(
                &self.root,
                &self.stem,
                original,
                cancel,
                self.policy,
            )
        } else {
            crate::clipboard_cache::stage_with_policy(
                &self.root,
                &self.stem,
                png,
                cancel,
                self.policy,
            )
        }
        .map_err(|e| e.to_string())
    }
}
