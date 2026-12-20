//! Fixed-size (`860 × 580` DIP) Direct2D Loom-style Preferences window across all seven aligned
//! tabs (`General`, `Shortcuts`, `Interactions`, `Naming`, `Cache`, `Network`, `About`).
//! Preserves one atomic modal `Draft` contract so invalid input never publishes partial changes.
use super::pin_layer_tree_paint;
use windows::Win32::Foundation::{HWND, POINT};

#[path = "preferences_actions.rs"]
mod preferences_actions;
#[path = "preferences_beautify_modal.rs"]
mod preferences_beautify_modal;
#[path = "preferences_beautify_modal_layout.rs"]
mod preferences_beautify_modal_layout;
#[path = "preferences_beautify_modal_paint.rs"]
mod preferences_beautify_modal_paint;
#[path = "preferences_dpi.rs"]
mod preferences_dpi;
#[path = "preferences_dropdown.rs"]
mod preferences_dropdown;
#[path = "preferences_geometry.rs"]
mod preferences_geometry;
#[path = "preferences_geometry_shortcuts.rs"]
mod preferences_geometry_shortcuts;
#[path = "preferences_layout.rs"]
mod preferences_layout;
#[path = "preferences_paint.rs"]
mod preferences_paint;
#[path = "preferences_paint_shortcuts.rs"]
mod preferences_paint_shortcuts;
#[path = "preferences_paint_tabs.rs"]
mod preferences_paint_tabs;
#[path = "preferences_paint_tabs_extra.rs"]
mod preferences_paint_tabs_extra;
#[path = "preferences_paint_tabs_text.rs"]
mod preferences_paint_tabs_text;
#[path = "preferences_selects.rs"]
mod preferences_selects;
#[path = "preferences_shortcuts_catalog.rs"]
mod preferences_shortcuts_catalog;
#[path = "preferences_theme.rs"]
mod preferences_theme;
#[path = "preferences_watermark_modal.rs"]
mod preferences_watermark_modal;
#[path = "preferences_watermark_modal_actions.rs"]
mod preferences_watermark_modal_actions;
#[path = "preferences_watermark_modal_layout.rs"]
mod preferences_watermark_modal_layout;
#[path = "preferences_watermark_modal_paint.rs"]
mod preferences_watermark_modal_paint;
#[path = "preferences_watermark_modal_text.rs"]
mod preferences_watermark_modal_text;
#[path = "preferences_window.rs"]
mod preferences_window;
#[path = "preferences_window_edits.rs"]
mod preferences_window_edits;

pub(in crate::desktop) use preferences_layout::{
    Draft, GeneralDraft, InteractionsDraft, Page, StorageClears, StorageStats,
};

pub(super) unsafe fn show(
    owner: HWND,
    page: Page,
    anchor: Option<POINT>,
    initial: Draft,
) -> Option<Draft> {
    preferences_window::run_modal(owner, page, anchor, initial)
}

#[cfg(test)]
#[path = "preferences_lifecycle_tests.rs"]
mod lifecycle;

#[cfg(test)]
#[path = "preferences_dialog_tests.rs"]
mod tests;
