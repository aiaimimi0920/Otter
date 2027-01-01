//! Otter local session documents, settings, capture/clipboard history, and collaborative edit persistence.
pub(crate) use otter_core::*;
#[cfg(windows)]
pub(crate) use otter_media::image_decode_core as image_decode;
pub(crate) use otter_media::*;
pub(crate) use otter_runtime::*;
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub mod annotation_text_measure;
pub mod app_settings_document;
pub mod art_issuer_trust_document;
pub mod cache_policy;
#[cfg(windows)]
pub mod capture_file;
#[cfg(windows)]
pub mod capture_history;
#[cfg(windows)]
pub mod clipboard_cache;
#[cfg(windows)]
pub mod clipboard_history;
pub mod loom_base64;
pub mod loom_locale_identifier;
pub mod projection_edit;
#[cfg(windows)]
pub mod projection_snapshot;
pub mod session_append;
pub mod session_art;
pub mod session_art_batch;
pub mod session_art_write;
pub mod session_assets;
pub mod session_capture;
#[cfg(windows)]
pub mod session_capture_original;
pub mod session_coordinates;
pub mod session_crop;
pub mod session_crop_write;
pub mod session_document;
#[cfg(windows)]
pub mod session_file_guard;
#[cfg(windows)]
pub mod session_file_replace;
#[cfg(windows)]
pub mod session_file_write;
pub mod session_library;
pub mod session_minified;
pub mod session_projection_scope;
pub mod session_source;
pub mod session_window;
pub mod session_window_write;
pub mod session_write;
pub mod settings_source;
#[cfg(windows)]
pub mod settings_update;
pub mod unit_node_settings;

#[cfg(all(windows, any(test, feature = "test-support")))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
#[path = "../../tests/support/process.rs"]
mod test_process;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use temp_root::test_temp_root;
