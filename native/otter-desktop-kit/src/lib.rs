//! Shared Windows desktop UI kit: native menus, modal chrome, Graphite theme, color dialog, clipboard base, and test fixtures.
pub(crate) use otter_core::{byte_budget, long_capture, pixels, stroke_style, viewport};
#[cfg(windows)]
pub(crate) use otter_media::{
    image_decode_core, image_thumbnail, live_input, live_viewport, loom_execution_signal,
};
#[cfg(windows)]
pub(crate) use otter_runtime::edit_worker_budget;
#[cfg(windows)]
pub(crate) use otter_surface_engine::{image_decode, software_dib};
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub mod buffered_paint;
#[cfg(windows)]
pub mod chrome_skin;
#[cfg(windows)]
pub mod clipboard_base;
#[cfg(windows)]
pub mod clipboard_dib;
#[cfg(windows)]
pub mod clipboard_files;
#[cfg(windows)]
pub mod clipboard_text;
#[cfg(windows)]
pub mod color_dialog;
#[cfg(windows)]
pub mod d2d_dc;
#[cfg(windows)]
pub mod dialog_controls;
#[cfg(windows)]
pub mod export_archive_directory;
#[cfg(windows)]
pub mod export_archive_file;
#[cfg(windows)]
pub mod file_dialog;
#[cfg(windows)]
pub mod folder_dialog;
#[cfg(windows)]
pub mod foundation;
#[cfg(windows)]
pub mod host_apartment;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod modal_bitmap_fixture;
#[cfg(windows)]
pub mod modal_message;
#[cfg(windows)]
pub mod modal_shell;
#[cfg(windows)]
pub mod modal_slider;
#[cfg(windows)]
pub mod native_menu;
#[cfg(windows)]
pub mod popup_frozen_worker;
#[cfg(windows)]
pub mod preview_dib;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod private_desktop;
#[cfg(windows)]
pub mod render_frame;
#[cfg(windows)]
pub mod session_end;
#[cfg(windows)]
pub mod shell_path;
#[cfg(windows)]
pub mod smoke_timing;
#[cfg(windows)]
pub mod strip_theme;
#[cfg(windows)]
pub mod thumbnail_display;
#[cfg(windows)]
pub mod tool_panel_font;
#[cfg(windows)]
pub mod unit_id;
#[cfg(windows)]
pub mod win_prelude;
#[cfg(windows)]
pub mod window_input_event;
