//! Adapt the desktop image to the media compositor without copying its backing buffer.
use super::{AtomicBool, IWICBitmap, Image, Result};
pub(in crate::desktop) use otter_media::export_beautify::{Header, Settings};
use otter_media::{capture_color::SdrFrame, export_beautify};

fn into_image(frame: SdrFrame) -> Image {
    Image {
        width: frame.width,
        height: frame.height,
        pixels: frame.pixels,
    }
}

pub(in crate::desktop) fn apply(
    bitmap: &IWICBitmap,
    settings: &Settings,
    cancel: &AtomicBool,
) -> Result<Image> {
    export_beautify::apply(bitmap, settings, cancel).map(into_image)
}

pub(in crate::desktop) fn compose_scaled(
    inner: &Image,
    settings: &Settings,
    scale: f64,
    cancel: &AtomicBool,
) -> Result<Image> {
    let frame = SdrFrame {
        width: inner.width,
        height: inner.height,
        // Pixels shares both storage and its existing budget lease via Arc.
        pixels: inner.pixels.clone(),
    };
    export_beautify::compose_scaled(&frame, settings, scale, cancel).map(into_image)
}
