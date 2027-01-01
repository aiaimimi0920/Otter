//! Otter Windows screen recording HUD, countdown/frame/webcam overlays, export studio dialog, codecs, and atomic recording publication.
#![allow(unused_imports)]

pub(crate) use otter_core::*;
pub(crate) use otter_media::*;
pub(crate) use otter_runtime::*;
#[cfg(windows)]
pub(crate) use otter_surface_engine::software_dib;
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub(crate) use otter_capture_ui::{capture, capture_job};
#[cfg(windows)]
pub(crate) use otter_desktop_kit::{
    buffered_paint, chrome_skin, clipboard_files as clipboard, file_dialog,
    folder_dialog as session_asset_dialog, foundation,
    host_apartment::{Apartment, Window},
    modal_message, modal_shell, modal_slider, render_frame, shell_path as silent_quick_save,
    strip_theme, thumbnail_display, win_prelude,
};
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_desktop_kit::{
    modal_bitmap_fixture, private_desktop as workspace_window_fixture,
};
#[cfg(windows)]
pub(crate) use otter_media::image_decode_core as image;

#[cfg(windows)]
pub(crate) mod annotation_text {
    pub(crate) use otter_session_store::annotation_text_measure::shared_factory;
}

#[cfg(windows)]
pub(crate) mod crop_input {
    pub(crate) use otter_desktop_kit::preview_dib::Dib;
}

#[cfg(windows)]
pub(crate) mod export_image_autosave {
    pub(crate) use otter_desktop_kit::export_archive_directory::{grant, grant_default, Target};
    pub(crate) mod archive_file {
        pub(crate) use otter_desktop_kit::export_archive_file::Staged;

        pub(crate) fn prepare_recording(
            directory: &std::fs::File,
            source: otter_runtime::record_session::Recording,
            choice: crate::record_entry::codec::Choice,
            cancel: &std::sync::atomic::AtomicBool,
        ) -> std::io::Result<Staged> {
            prepare_recording_with_sync(directory, source, choice, cancel, std::fs::File::sync_all)
        }

        pub(crate) fn prepare_recording_with_sync(
            directory: &std::fs::File,
            source: otter_runtime::record_session::Recording,
            choice: crate::record_entry::codec::Choice,
            cancel: &std::sync::atomic::AtomicBool,
            sync: impl FnOnce(&std::fs::File) -> std::io::Result<()>,
        ) -> std::io::Result<Staged> {
            Staged::prepare_movie(directory, choice.format.extension(), cancel, sync, |out| {
                crate::record_entry::codec::encode(source, out, choice, cancel)
            })
        }

        pub(crate) fn prepare_direct_mp4(
            directory: &std::fs::File,
            source: &mut otter_runtime::record_session::Recording,
            cancel: &std::sync::atomic::AtomicBool,
        ) -> std::io::Result<Staged> {
            Staged::prepare_movie(
                directory,
                crate::record_entry::codec::Format::Mp4.extension(),
                cancel,
                std::fs::File::sync_all,
                |out| crate::record_entry::codec::copy_direct_mp4(source, out, cancel),
            )
        }
    }
}

#[cfg(windows)]
pub trait BoardSession {
    fn canvas_hwnd(&self) -> windows::Win32::Foundation::HWND;
    fn is_closed(&self) -> bool;
    unsafe fn set_bounds(&self, next: windows::Win32::Foundation::RECT);
}

#[cfg(windows)]
pub type SpawnBoardFn = unsafe fn(
    windows::Win32::Foundation::HWND,
    windows::Win32::Foundation::RECT,
    bool,
    bool,
    bool,
) -> windows::core::Result<Box<dyn BoardSession>>;

#[cfg(windows)]
pub type OpenRecordingFn =
    unsafe fn(windows::Win32::Foundation::HWND, std::path::PathBuf) -> windows::core::Result<()>;

#[cfg(windows)]
pub type ToastPositionFn =
    unsafe fn(windows::Win32::Foundation::RECT, u32, i32, i32, i32) -> (i32, i32);

#[cfg(windows)]
#[derive(Clone, Copy)]
pub struct RecordHooks {
    pub spawn_board: SpawnBoardFn,
    pub open_recording: OpenRecordingFn,
    pub toast_position: ToastPositionFn,
}

#[cfg(windows)]
static SPAWN_BOARD: std::sync::OnceLock<SpawnBoardFn> = std::sync::OnceLock::new();
#[cfg(windows)]
static OPEN_RECORDING: std::sync::OnceLock<OpenRecordingFn> = std::sync::OnceLock::new();
#[cfg(windows)]
static TOAST_POSITION: std::sync::OnceLock<ToastPositionFn> = std::sync::OnceLock::new();

#[cfg(windows)]
pub fn install_hooks(hooks: RecordHooks) {
    let _ = SPAWN_BOARD.set(hooks.spawn_board);
    let _ = OPEN_RECORDING.set(hooks.open_recording);
    let _ = TOAST_POSITION.set(hooks.toast_position);
}

#[cfg(windows)]
pub fn install_toast_position(hook: ToastPositionFn) {
    let _ = TOAST_POSITION.set(hook);
}

#[cfg(windows)]
pub(crate) unsafe fn spawn_board_session(
    owner: windows::Win32::Foundation::HWND,
    bounds: windows::Win32::Foundation::RECT,
    show_save_pin: bool,
    recording: bool,
    whiteboard: bool,
) -> windows::core::Result<Box<dyn BoardSession>> {
    let Some(hook) = SPAWN_BOARD.get() else {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            "Recording overlay board unavailable",
        ));
    };
    hook(owner, bounds, show_save_pin, recording, whiteboard)
}

#[cfg(windows)]
pub(crate) unsafe fn open_recorded_animation(
    owner: windows::Win32::Foundation::HWND,
    path: std::path::PathBuf,
) -> windows::core::Result<()> {
    let Some(hook) = OPEN_RECORDING.get() else {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            "Recording animation opener unavailable",
        ));
    };
    hook(owner, path)
}

#[cfg(windows)]
pub(crate) unsafe fn toast_position(
    work: windows::Win32::Foundation::RECT,
    dpi: u32,
    w: i32,
    h: i32,
    m: i32,
) -> (i32, i32) {
    if let Some(hook) = TOAST_POSITION.get() {
        return hook(work, dpi, w, h, m);
    }
    (
        (work.right - w - m).max(work.left + m),
        (work.bottom - h - m).max(work.top + m),
    )
}

#[cfg(all(test, windows))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
pub(crate) use temp_root::test_temp_root;

#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod private_export_process;
#[cfg(windows)]
pub mod record_entry;
