//! Keep the host path stable; only scene-presentation contracts need the host.
pub use otter_media::surface_text::*;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "surface_text_families_tests.rs"]
mod families;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "surface_text_overflow_tests.rs"]
mod overflow_tests;
