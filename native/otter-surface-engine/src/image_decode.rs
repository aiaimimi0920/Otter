//! Host image-decode facade re-exporting core WIC decoding from otter-media alongside surface, shader, sticker, and tile decoders.
pub use otter_media::image_decode_core::*;
use std::sync::atomic::AtomicBool;
use windows::core::Result;

#[path = "image_decode_shader.rs"]
pub mod shader;
#[path = "image_decode_sticker.rs"]
pub mod sticker;
#[path = "surface_image_decode.rs"]
pub mod surface;
#[path = "image_decode_tile.rs"]
pub mod tile;

/// Extension methods attaching surface, sticker, and tile decoders to `otter_media::image_decode_core::Image`.
pub trait ImageDecodeExt: Sized {
    #[cfg(any(
        test,
        debug_assertions,
        feature = "smoke-test",
        feature = "test-support"
    ))]
    fn from_surface_sized(
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<(Self, [f32; 2])>;
    fn from_surface_sized_scoped(
        scope: Option<&str>,
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<(Self, [f32; 2])>;
    fn from_surface(
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<Self>;
    fn from_sticker(bytes: &[u8], cancel: &AtomicBool) -> Result<Self>;
    fn from_tile(
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<Self>;
    #[cfg(any(test, feature = "test-support"))]
    fn webp_for_test() -> Vec<u8>;
    #[cfg(any(test, feature = "test-support"))]
    fn webp_p3_for_test() -> Vec<u8>;
    #[cfg(any(test, feature = "test-support"))]
    fn oriented_jpeg_for_test() -> Vec<u8>;
}

impl ImageDecodeExt for Image {
    #[cfg(any(
        test,
        debug_assertions,
        feature = "smoke-test",
        feature = "test-support"
    ))]
    fn from_surface_sized(
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<(Self, [f32; 2])> {
        surface::from_surface_sized(bytes, mime, dimensions, stopped)
    }
    fn from_surface_sized_scoped(
        scope: Option<&str>,
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<(Self, [f32; 2])> {
        surface::from_surface_sized_scoped(scope, bytes, mime, dimensions, stopped)
    }
    fn from_surface(
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<Self> {
        surface::from_surface(bytes, mime, dimensions, stopped)
    }
    fn from_sticker(bytes: &[u8], cancel: &AtomicBool) -> Result<Self> {
        sticker::from_sticker(bytes, cancel)
    }
    fn from_tile(
        bytes: &[u8],
        mime: &str,
        dimensions: Option<(u32, u32)>,
        stopped: impl Fn() -> bool,
    ) -> Result<Self> {
        tile::from_tile(bytes, mime, dimensions, stopped)
    }
    #[cfg(any(test, feature = "test-support"))]
    fn webp_for_test() -> Vec<u8> {
        surface::webp_for_test()
    }
    #[cfg(any(test, feature = "test-support"))]
    fn webp_p3_for_test() -> Vec<u8> {
        surface::tests::webp::color::webp_p3_for_test()
    }
    #[cfg(any(test, feature = "test-support"))]
    fn oriented_jpeg_for_test() -> Vec<u8> {
        surface::tests::orientation::oriented_jpeg_for_test()
    }
}
