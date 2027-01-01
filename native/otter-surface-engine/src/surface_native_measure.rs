//! Compatibility path for the media-owned measurement engine and host rendering tests.
pub use otter_media::surface_native_measure::*;

#[cfg(test)]
#[path = "surface_native_measure_tests.rs"]
mod tests;
