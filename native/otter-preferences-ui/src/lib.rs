//! Otter Windows Direct2D Preferences dialog, Beautify/Watermark sheets, and blind watermark detector.
pub(crate) use otter_core::{
    blur, display_language, pixels, shortcut_policy, shortcut_presets, stroke_style, viewport,
    watermark_settings,
};
#[cfg(windows)]
pub(crate) use otter_desktop_kit::{color_dialog, win_prelude};
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_desktop_kit::{d2d_dc, modal_bitmap_fixture};
#[cfg(all(test, windows))]
pub(crate) use otter_desktop_kit::{
    host_apartment::{Apartment, Window},
    private_desktop as workspace_window_fixture,
};
pub(crate) use otter_media::{autostart, export_beautify, file_naming, file_naming_settings};
#[cfg(test)]
pub(crate) use otter_session_store::capture_history;
pub(crate) use otter_session_store::{
    app_settings_document, cache_policy, clipboard_cache, session_library, session_source,
};
#[cfg(windows)]
pub(crate) use otter_surface_engine::image_decode;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_surface_engine::software_dib;
pub(crate) use otter_ui_text::ui_text;
#[cfg(windows)]
pub(crate) use otter_updater::app_updater;

#[cfg(all(windows, any(test, feature = "test-support")))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
pub(crate) mod temp_root;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use temp_root::test_temp_root;

/// Export-owned preview and default-save callback boundary for the shared watermark sheet.
#[cfg(windows)]
pub trait WatermarkContext {
    fn update(&mut self, mark: &otter_core::watermark_settings::Settings, diagnostic: bool);
    fn poll(&mut self) -> bool;
    fn save_default(
        &mut self,
        mark: &otter_core::watermark_settings::Settings,
    ) -> Result<(), String>;
    fn lens_labels(&self, enabled: bool, valid: bool, xray: bool) -> (String, String);
    fn image(&self, xray: bool) -> Option<&otter_media::image_decode_core::Image>;
}

#[cfg(windows)]
pub mod preferences_dialog;
#[cfg(windows)]
pub mod watermark_detector;
