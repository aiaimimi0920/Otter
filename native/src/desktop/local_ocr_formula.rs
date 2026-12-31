//! Keep native gesture, menu and WinRT fixtures at the desktop boundary.
pub(in crate::desktop) use otter_media::local_ocr_formula::{retain_unedited, selection_scene};

#[cfg(test)]
#[path = "local_ocr_formula_tests.rs"]
mod tests;
