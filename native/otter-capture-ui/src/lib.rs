//! Otter Windows capture acquisition, region/boolean selector, loupe HUD, wait dialogs, clean window capture, and dynamic capture jobs.
#![allow(unused_imports)]

pub(crate) use otter_core::*;
pub(crate) use otter_media::*;
pub(crate) use otter_runtime::*;
pub(crate) use otter_session_store::{
    cache_policy, clipboard_cache, session_capture, session_window,
};
#[cfg(windows)]
pub(crate) use otter_surface_engine::{image_decode, software_dib};
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub(crate) use otter_desktop_kit::{
    buffered_paint, chrome_skin, clipboard_base, clipboard_text, foundation,
    host_apartment::{Apartment, Window},
    modal_message, modal_shell, render_frame, session_end, strip_theme, tool_panel_font,
    win_prelude,
};
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_desktop_kit::{
    modal_bitmap_fixture, private_desktop as workspace_window_fixture,
};
#[cfg(windows)]
pub(crate) use otter_media::{
    capture_selector_input as capture_selection, capture_windows, image_decode_core as image,
};

#[cfg(windows)]
pub type CopyRegionFn = unsafe fn(
    windows::Win32::Foundation::HWND,
    &otter_media::image_decode_core::Image,
    windows::Win32::Foundation::RECT,
    windows::Win32::Foundation::POINT,
) -> windows::core::Result<()>;

#[cfg(windows)]
static COPY_REGION: std::sync::OnceLock<CopyRegionFn> = std::sync::OnceLock::new();

#[cfg(windows)]
pub fn install_copy_region(hook: CopyRegionFn) {
    let _ = COPY_REGION.set(hook);
}

#[cfg(windows)]
pub(crate) mod clipboard {
    pub(crate) use otter_desktop_kit::clipboard_text::{
        copy_checked as copy_text_checked, copy_color,
    };

    pub(crate) unsafe fn copy_region(
        owner: windows::Win32::Foundation::HWND,
        image: &otter_media::image_decode_core::Image,
        rect: windows::Win32::Foundation::RECT,
        origin: windows::Win32::Foundation::POINT,
        _release_archive: Option<&()>,
    ) -> windows::core::Result<()> {
        if let Some(hook) = crate::COPY_REGION.get() {
            return hook(owner, image, rect, origin);
        }
        let size = otter_desktop_kit::clipboard_base::dib_size(image, rect)?;
        otter_desktop_kit::clipboard_base::publish(owner, 8, size, |bytes| {
            otter_desktop_kit::clipboard_base::encode_dib(image, rect, bytes)
        })
    }
}

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod capture_boolean_mask_delivery;
#[cfg(windows)]
pub mod capture_crop;
#[cfg(windows)]
pub mod capture_dynamic;
#[cfg(windows)]
pub mod capture_job;
#[cfg(windows)]
pub mod capture_loupe_window;
#[cfg(windows)]
pub mod capture_monitors;
#[cfg(windows)]
pub mod capture_pixel;
#[cfg(windows)]
pub mod capture_region;
#[cfg(windows)]
pub mod capture_window_clean;
#[cfg(windows)]
pub mod capture_window_meta;
