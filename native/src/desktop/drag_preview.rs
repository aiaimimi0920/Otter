//! Drag-out thumbnails: scale composed WIC bitmaps in background into nonpremultiplied BGRA, with a 256-pixel longest edge.
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Imaging::*;
pub const MAX_EDGE: u32 = 256;
#[derive(Clone)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub pixels: crate::pixels::Pixels,
}
#[cfg(test)]
fn dimensions(width: u32, height: u32) -> Result<(u32, u32)> {
    bounded_dimensions(width, height, MAX_EDGE)
}
pub(super) fn bounded_dimensions(width: u32, height: u32, max: u32) -> Result<(u32, u32)> {
    if width == 0 || height == 0 {
        return Err(Error::new(E_INVALIDARG, "Empty drag preview"));
    }
    let edge = width.max(height);
    if edge <= max {
        return Ok((width, height));
    }
    Ok((
        ((width as u64 * max as u64) / edge as u64).max(1) as u32,
        ((height as u64 * max as u64) / edge as u64).max(1) as u32,
    ))
}
pub(super) fn prepare(factory: &IWICImagingFactory, source: &IWICBitmap) -> Result<Preview> {
    prepare_bounded(factory, source, MAX_EDGE)
}
pub(super) fn prepare_bounded(
    factory: &IWICImagingFactory,
    source: &IWICBitmap,
    max: u32,
) -> Result<Preview> {
    // Shell helpers premultiply internally; deliver straight alpha to avoid
    // darkening translucent images again.
    prepare_bounded_format(factory, source, max, &GUID_WICPixelFormat32bppBGRA)
}

pub(super) fn prepare_bounded_pbgra(
    factory: &IWICImagingFactory,
    source: &IWICBitmap,
    max: u32,
) -> Result<Preview> {
    prepare_bounded_format(factory, source, max, &GUID_WICPixelFormat32bppPBGRA)
}

fn prepare_bounded_format(
    factory: &IWICImagingFactory,
    source: &IWICBitmap,
    max: u32,
    format: &windows::core::GUID,
) -> Result<Preview> {
    unsafe {
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let (width, height) = bounded_dimensions(width, height, max)?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(source, width, height, WICBitmapInterpolationModeFant)?;
        let converted = WICConvertBitmapSource(format, &scaler)?;
        let size = (width * height * 4) as usize;
        let mut lease = crate::pixels::reserve(size)
            .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Drag preview budget exhausted"))?;
        let mut bytes = vec![0; size];
        if !lease.grow_to(bytes.capacity()) {
            return Err(Error::new(
                E_OUTOFMEMORY,
                "Drag preview capacity exceeds budget",
            ));
        }
        converted.CopyPixels(std::ptr::null(), width * 4, &mut bytes)?;
        Ok(Preview {
            width,
            height,
            pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_preserve_aspect_without_upscaling_or_zero_thin_edges() {
        assert_eq!(dimensions(800, 400).unwrap(), (256, 128));
        assert_eq!(dimensions(400, 800).unwrap(), (128, 256));
        assert_eq!(dimensions(12, 4).unwrap(), (12, 4));
        assert_eq!(dimensions(u32::MAX, 1).unwrap(), (256, 1));
        assert!(dimensions(0, 1).is_err());
    }
    #[test]
    fn wic_preview_is_bounded_straight_alpha_and_matches_final_composition() {
        let image = crate::desktop::image::Image {
            width: 800,
            height: 400,
            pixels: vec![255; 800 * 400 * 4].into(),
        };
        let (png, preview) =
            crate::desktop::export::png_with_opacity(&image, &Default::default(), 0.5).unwrap();
        assert_eq!((preview.width, preview.height), (256, 128));
        assert_eq!(preview.pixels.len(), 256 * 128 * 4);
        assert!(preview.pixels.chunks_exact(4).all(|pixel| pixel[0] >= 250
            && pixel[1] >= 250
            && pixel[2] >= 250
            && (127..=128).contains(&pixel[3])));
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
