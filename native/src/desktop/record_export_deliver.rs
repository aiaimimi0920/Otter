//! Safe single-segment recording filename validation and atomic publication
//! straight into `<profile>/saved/` (or explicit Save As folder) + `CF_HDROP` copy.
use super::*;
use crate::desktop::{
    capture, clipboard,
    export_image_autosave::{archive_file::Staged, grant_default, Target},
    session_asset_dialog,
};
use otter_core::record_timecode::sanitize_recording_stem;
use std::{
    ffi::OsStr,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use windows::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT, System::SystemInformation::GetLocalTime,
};

pub(in crate::desktop::record_entry) struct Delivery {
    pub choice: Choice,
    pub stem: String,
    pub folder: Option<PathBuf>,
}

pub(in crate::desktop::record_entry) fn default_recording_stem() -> String {
    let st = unsafe { GetLocalTime() };
    format!(
        "Recording_{:04}{:02}{:02}_{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

pub(in crate::desktop::record_entry) fn validated_stem(
    raw: &str,
) -> std::result::Result<String, &'static str> {
    sanitize_recording_stem(raw).ok_or("record-export-name-invalid")
}

pub(in crate::desktop::record_entry) fn verified_published_file(
    path: &Path,
) -> std::result::Result<PathBuf, String> {
    let parent = path.parent().ok_or("Missing folder")?;
    let _pins = crate::install_file_leases::directories(parent, |_, _| Ok(()))
        .map_err(|e| e.to_string())?;
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err("Target is not a regular file".into());
    }
    let canon_parent = parent.canonicalize().map_err(|e| e.to_string())?;
    let canon_path = path.canonicalize().map_err(|e| e.to_string())?;
    if canon_path.parent() != Some(&*canon_parent) {
        return Err("Published recording escapes folder".into());
    }
    Ok(canon_path)
}

pub(in crate::desktop::record_entry) fn resolve_default_saved_target(
) -> std::result::Result<Arc<Target>, String> {
    let ov = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
    let local = std::env::var_os("LOCALAPPDATA");
    let root = crate::settings_profile::select(None, ov.as_deref(), local.as_deref(), false)
        .and_then(|s| {
            s.and_then(|v| v.path.parent().map(Path::to_path_buf))
                .ok_or("Missing native profile")
        })
        .map_err(str::to_owned)?;
    grant_default(&root)
}

pub(in crate::desktop::record_entry) fn publish_recording_to_target(
    target: &Target,
    movie: Recording,
    choice: Choice,
    stem: &str,
    cancel: &AtomicBool,
) -> io::Result<PathBuf> {
    let safe_stem = validated_stem(stem)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid recording stem"))?;
    let dirs = target.pin_directories()?;
    let leaf = dirs
        .last()
        .ok_or_else(|| io::Error::other("Missing target directory"))?;
    let prepared = Staged::prepare_recording(leaf, movie, choice, cancel)?;
    let basename = prepared.commit_recording_named(&safe_stem)?;
    Ok(target.path().join(basename))
}

pub(in crate::desktop::record_entry) unsafe fn publish_to_default_saved(
    owner: HWND,
    anchor: Option<RECT>,
    movie: Recording,
    choice: Choice,
    stem: Option<&str>,
) -> Result<Option<PathBuf>> {
    let target = resolve_default_saved_target().map_err(fail)?;
    let chosen_stem = stem
        .map(str::to_owned)
        .unwrap_or_else(default_recording_stem);
    // Completing a direct recording commits the only sealed copy. An
    // accidental Escape in the progress dialog must not discard it.
    let cancellable = !movie.direct_mp4();
    let out = capture::stage_video_near(owner, anchor, cancellable, move |cancel| {
        publish_recording_to_target(&target, movie, choice, &chosen_stem, cancel)
            .map_err(|e| e.to_string())
    })
    .map_err(fail)?;
    Ok(out.filter(|_| IsWindow(Some(owner)).as_bool()))
}

pub(in crate::desktop::record_entry) unsafe fn publish_to_chosen_folder(
    owner: HWND,
    anchor: Option<RECT>,
    movie: Recording,
    choice: Choice,
    stem: &str,
    path: PathBuf,
) -> Result<Option<PathBuf>> {
    let chosen_stem = validated_stem(stem).map_err(fail)?;
    let dirs = crate::install_file_leases::directories(&path, |_, _| Ok(())).map_err(fail)?;
    let folder = path.clone();
    let out = capture::stage_video_near(owner, anchor, true, move |cancel| {
        Staged::prepare_recording(
            dirs.last().expect("leased directory"),
            movie,
            choice,
            cancel,
        )
        .and_then(|stage| stage.commit_recording_named(&chosen_stem))
        .map(|name| (folder.join(name), dirs))
        .map_err(|e| e.to_string())
    })
    .map_err(fail)?;
    Ok(out
        .filter(|_| IsWindow(Some(owner)).as_bool())
        .map(|(saved, _dirs)| saved))
}

pub(in crate::desktop::record_entry) unsafe fn copy_file_copy_to_folder(
    owner: HWND,
    src: &Path,
) -> Result<()> {
    let src = src.to_owned();
    let Some(dir) = session_asset_dialog::choose_path(owner, ui_text::text("record-folder"))?
    else {
        return Ok(());
    };
    capture::stage_video_near(owner, None, true, move |cancel| {
        let parent = src.parent().ok_or("Missing source folder")?;
        let _source_pins = crate::install_file_leases::directories(parent, |_, _| Ok(()))
            .map_err(|e| e.to_string())?;
        let mut source = crate::install_file_leases::binary(&src).map_err(|e| e.to_string())?;
        let pins = crate::install_file_leases::directories(&dir, |_, _| Ok(()))
            .map_err(|e| e.to_string())?;
        let stem = src
            .file_stem()
            .and_then(OsStr::to_str)
            .ok_or("Invalid recording name")?;
        let ext = src
            .extension()
            .and_then(OsStr::to_str)
            .ok_or("Missing recording extension")?;
        Staged::new(pins.last().ok_or("Missing target directory")?)
            .and_then(|stage| stage.publish_stream(&mut source, stem, ext, cancel))
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .map(drop)
    .map_err(fail)
}

pub(in crate::desktop::record_entry) unsafe fn copy_published_to_clipboard(
    owner: HWND,
    path: &Path,
) -> Result<()> {
    let canonical = verified_published_file(path).map_err(fail)?;
    let display = crate::desktop::silent_quick_save::shell_display_path(&canonical);
    clipboard::copy_files(owner, &[PathBuf::from(display.into_owned())])
}
