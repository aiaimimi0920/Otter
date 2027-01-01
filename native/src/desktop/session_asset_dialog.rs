//! Explicit session-image-directory selection; delegates Win32 COM path picking to otter-desktop-kit.
use super::session_asset_root::Root;
pub(super) use otter_desktop_kit::folder_dialog::{choose_local, choose_path, save_pdf};
use windows::core::Result;
use windows::Win32::Foundation::HWND;

pub(super) unsafe fn choose(owner: HWND) -> Result<Option<Root>> {
    choose_with_title(owner, crate::ui_text::text("session-assets-title"))
}
pub(super) unsafe fn choose_workflow(owner: HWND) -> Result<Option<Root>> {
    choose_with_title(owner, crate::ui_text::text("session-archive-title"))
}
unsafe fn choose_with_title(owner: HWND, title: &str) -> Result<Option<Root>> {
    choose_path(owner, title)?
        .map(|p| Root::open(&p))
        .transpose()
}
