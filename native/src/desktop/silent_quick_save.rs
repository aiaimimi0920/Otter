//! Zero-modal background quick-save to profile `saved/` with reparse validation, atomic increment, and `SHOpenFolderAndSelectItems` locate.
use super::{
    image::Image,
    quick_access_dock::{finish_card, Receipt},
    silent_capture_job::{self, Jobs},
    silent_capture_toast::{self, Action, Tone},
    State,
};
use std::{
    borrow::Cow,
    cell::RefCell,
    ffi::{OsStr, OsString},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "silent_quick_save_toast_tests.rs"]
mod tests;

// The host dispatches drag_input (0x4F62) before procedure_tasks.
pub(super) const TIMER: usize = 0x4F7A;

// Only the localised stage key crosses onto the card; keep raw OS details off the overlay.
type Failure = (&'static str, String);
thread_local! {
    static JOBS: RefCell<Jobs<(Result<PathBuf, Failure>, POINT)>> = const { RefCell::new(Jobs::new()) };
}
struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ILFree(Some(self.0.cast_const())) };
        }
    }
}

fn resolve_profile_root() -> Result<PathBuf, String> {
    let ov = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
    let local = std::env::var_os("LOCALAPPDATA");
    crate::settings_profile::select(None, ov.as_deref(), local.as_deref(), false)
        .and_then(|s| {
            s.and_then(|v| v.path.parent().map(Path::to_path_buf))
                .ok_or("Missing native profile")
        })
        .map_err(str::to_owned)
}

unsafe fn warn(hwnd: HWND, anchor: POINT, card: Option<u64>, reason: &'static str, error: &str) {
    eprintln!("native-silent-quick-save: {error}");
    if let Some(id) = card {
        finish_card(id, Receipt::Failed(reason));
        return;
    }
    let _ = silent_capture_toast::show(
        hwnd,
        Some(anchor),
        Tone::Warning,
        crate::ui_text::text("toast-save-failed"),
        "",
        Action::None,
        Some(3200),
    );
}

pub(super) unsafe fn retire(owner: Option<HWND>) {
    if let Some((id, ticket)) = JOBS.with_borrow_mut(|jobs| jobs.retire(owner, TIMER)) {
        super::quick_access_dock::cancel_progress(id, ticket);
    }
}

pub(super) unsafe fn start(hwnd: HWND, state: &State, image: Image, origin: POINT) {
    start_card(hwnd, state, image, origin, None);
}
pub(super) unsafe fn start_card(
    hwnd: HWND,
    state: &State,
    image: Image,
    origin: POINT,
    card: Option<u64>,
) {
    let ticket = silent_capture_job::supersede();
    let anchor = POINT {
        x: origin.x.saturating_add(image.width as i32 / 2),
        y: origin.y.saturating_add(image.height as i32 / 2),
    };
    let root = match resolve_profile_root() {
        Ok(root) => root,
        Err(err) => {
            warn(hwnd, anchor, card, "qa-notice-folder", &err);
            return;
        }
    };
    let Some(stem) = super::export_naming::render_capture_stem(state, (image.width, image.height))
    else {
        warn(
            hwnd,
            anchor,
            card,
            "qa-notice-filename",
            "Cannot render PNG filename",
        );
        return;
    };
    let launch = JOBS.with_borrow_mut(|jobs| {
        jobs.start_for_card(
            hwnd,
            ticket,
            TIMER,
            "otter-silent-quick-save",
            card,
            move |stop| Ok((save_to_profile(root, stem, image, &stop.cancel), anchor)),
        )
    });
    if let Err(error) = launch {
        warn(hwnd, anchor, card, "qa-notice-worker", &error);
    } else if let Some(id) = card {
        finish_card(id, Receipt::Saving(ticket));
    }
}

fn save_to_profile(
    root: PathBuf,
    stem: String,
    image: Image,
    stop: &AtomicBool,
) -> Result<PathBuf, Failure> {
    let io_error = |e: std::io::Error| ("qa-notice-write", e.to_string());
    if stop.load(Ordering::Acquire) {
        return Err(("qa-notice-cancelled", "Quick-save cancelled".into()));
    }
    let directory = root.join("saved");
    for path in [&root, &directory] {
        crate::profile_directory::validate(path)
            .map_err(|e| ("qa-notice-folder", e.to_string()))?;
    }
    let pins = crate::profile_directory::pin(&directory)
        .map_err(|e| ("qa-notice-folder", e.to_string()))?;
    for path in [&root, &directory] {
        crate::profile_directory::validate(path)
            .map_err(|e| ("qa-notice-folder", e.to_string()))?;
    }
    let mark = super::export_job::ExportPreference::load(Some(&root))
        .map_err(|e| ("qa-notice-settings", e.to_string()))?
        .mark;
    let raw =
        super::export::png_raw(&image, stop).map_err(|e| ("qa-notice-encode", e.to_string()))?;
    drop(image);
    let png = super::export::watermark::disk_png_with(raw, &mark, &Default::default(), stop)
        .map_err(|e| ("qa-notice-watermark", e.to_string()))?;
    let stage = super::export_image_autosave::archive_file::Staged::new(
        pins.last().expect("profile pins include saved directory"),
    )
    .map_err(io_error)?;
    let name = stage
        .publish_incremented(&png, &stem, "png", stop)
        .map_err(io_error)?;
    Ok(directory.join(name))
}

pub(super) unsafe fn poll(hwnd: HWND, _state: &State) {
    let card = JOBS.with_borrow(Jobs::active_card);
    let Some((_, result)) = JOBS.with_borrow_mut(|jobs| jobs.take_result(hwnd, TIMER)) else {
        return;
    };
    let (result, anchor) = result.unwrap_or_else(|err| {
        (
            Err(("qa-notice-worker", err)),
            silent_capture_toast::cursor(),
        )
    });
    match result {
        Ok(path) => {
            if let Some(id) = card {
                finish_card(id, Receipt::Saved(path));
                return;
            }
            let name = path
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or("saved.png");
            let title = crate::ui_text::format("toast-save-done", &[("name", name.into())]);
            let _ = silent_capture_toast::show(
                hwnd,
                Some(anchor),
                Tone::Success,
                title,
                "",
                Action::Locate(path),
                Some(2000),
            );
        }
        Err((reason, err)) => warn(hwnd, anchor, card, reason, &err),
    }
}

pub(super) fn shell_display_path(path: &Path) -> Cow<'_, OsStr> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    const VERBATIM: [u16; 4] = [92, 92, 63, 92];
    const UNC: [u16; 4] = [85, 78, 67, 92];
    if wide.starts_with(&VERBATIM) {
        let start = if wide[4..].starts_with(&UNC) {
            wide[6..8].copy_from_slice(&[92, 92]);
            6
        } else {
            4
        };
        return Cow::Owned(OsString::from_wide(&wide[start..]));
    }
    Cow::Borrowed(path.as_os_str())
}

pub(super) unsafe fn reveal_saved_file(path: &Path) -> Result<(), String> {
    let root = resolve_profile_root()?;
    let saved = root.join("saved");
    let _pins = crate::profile_directory::pin_existing(&saved).map_err(|e| e.to_string())?;
    let canon_path = checked_saved_file(&saved, path)?;
    reveal_checked(&canon_path)
}

// Only a committed export receipt supplies this path. Never run a shell command.
pub(super) unsafe fn reveal_export(path: &Path) -> Result<(), String> {
    let directory = path.parent().ok_or("Missing export directory")?;
    reveal_checked(&checked_saved_file(directory, path)?)
}
unsafe fn reveal_checked(canon_path: &Path) -> Result<(), String> {
    let _apartment = super::Apartment::new().map_err(|e| e.to_string())?;
    let display_path = shell_display_path(canon_path);
    let pidl = Pidl(ILCreateFromPathW(&HSTRING::from(&*display_path)));
    if pidl.0.is_null() {
        return Err("Cannot resolve Shell item for saved file".into());
    }
    SHOpenFolderAndSelectItems(pidl.0.cast_const(), None, 0).map_err(|e| e.to_string())
}

pub(super) fn checked_saved_file(saved: &Path, path: &Path) -> Result<PathBuf, String> {
    let io_error = |e: std::io::Error| e.to_string();
    // Only direct children are ever published. Don't follow an arbitrary intermediate directory.
    if path.parent() != Some(saved) {
        return Err("Saved file escapes trusted directory".into());
    }
    let meta = std::fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err("Saved item is not a regular file".into());
    }
    let canon_saved = saved.canonicalize().map_err(io_error)?;
    let canon_path = path.canonicalize().map_err(io_error)?;
    if canon_path.parent() != Some(&*canon_saved) {
        return Err("Saved file escapes trusted directory".into());
    }
    Ok(canon_path)
}

pub(super) fn shutdown() {
    unsafe { retire(None) };
    for worker in JOBS.with_borrow_mut(Jobs::drain) {
        let _ = worker.join();
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
fn test_wait_finished() {
    silent_capture_job::wait_finished(|| JOBS.with_borrow(Jobs::pending));
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn quick_save_distinguishes_cancellation_from_an_invalid_folder_before_encoding() {
    // The test executable is a file, never a profile. No settings, directory or PNG is created.
    let root = std::env::current_exe().unwrap();
    for (cancel, reason) in [(true, "qa-notice-cancelled"), (false, "qa-notice-folder")] {
        let image = Image {
            width: 1,
            height: 1,
            pixels: vec![255; 4].into(),
        };
        let result = save_to_profile(
            root.clone(),
            "fixture".into(),
            image,
            &AtomicBool::new(cancel),
        );
        assert_eq!(result.unwrap_err().0, reason);
        assert!(root.is_file());
    }
}
