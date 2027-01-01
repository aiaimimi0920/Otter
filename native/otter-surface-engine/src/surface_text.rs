//! Keep the host path stable; only scene-presentation contracts need the host.
pub use otter_media::surface_text::*;

#[cfg(test)]
#[path = "surface_text_families_tests.rs"]
mod families;
#[cfg(test)]
#[path = "surface_text_overflow_tests.rs"]
mod overflow_tests;
