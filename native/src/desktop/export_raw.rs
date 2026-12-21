//! Session-image encoding uses WIC pixel conversion only, without D2D devices or annotation/crop/window-opacity composition.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
#[path = "export_raw_alpha.rs"]
mod alpha;

enum Encoding {
    WicPremultiplied,
    Straight,
    Checkpoint,
}

pub(in crate::desktop) fn png_raw(
    image: &Image,
    cancel: &AtomicBool,
) -> Result<crate::pixels::Pixels> {
    encode_pixels(
        image.width,
        image.height,
        &image.pixels,
        Encoding::WicPremultiplied,
        cancel,
    )
}

/// Persisted base images require reversible restoration; preserve ordinary export's existing WIC rounding and Shader's straight contract.
pub(in crate::desktop) fn png_checkpoint(
    image: &Image,
    cancel: &AtomicBool,
) -> Result<crate::pixels::Pixels> {
    encode_pixels(
        image.width,
        image.height,
        &image.pixels,
        Encoding::Checkpoint,
        cancel,
    )
}

/// Shader already unpremultiplied according to browser contracts; retain straight BGRA without another PBGRA rounding pass.
pub(in crate::desktop) fn png_straight_bgra(
    width: u32,
    height: u32,
    pixels: &crate::pixels::Pixels,
    cancel: &AtomicBool,
) -> Result<crate::pixels::Pixels> {
    encode_pixels(width, height, pixels, Encoding::Straight, cancel)
}

fn encode_pixels(
    width: u32,
    height: u32,
    pixels: &crate::pixels::Pixels,
    encoding: Encoding,
    cancel: &AtomicBool,
) -> Result<crate::pixels::Pixels> {
    let _apartment = Apartment::new()?;
    let (wic, bitmap) = raw_bitmap(width, height, pixels, encoding, cancel)?;
    let (stream, size) = encode_bitmap(&wic, &bitmap.bitmap)?;
    drop(bitmap);
    check(cancel)?;
    if size > 64 * 1024 * 1024 {
        return Err(Error::new(
            E_FAIL,
            "Raw PNG exceeds session resource budget",
        ));
    }
    let pixels = stream_pixels(stream, size)?;
    // WIC and stream copying cannot be forcibly interrupted; even late cancellation forbids result delivery.
    check(cancel)?;
    Ok(pixels)
}

pub(in crate::desktop) fn clipboard_raw(
    image: &Image,
) -> Result<crate::desktop::clipboard_bitmap::Payload> {
    let _apartment = Apartment::new()?;
    let (wic, bitmap) = raw_bitmap(
        image.width,
        image.height,
        &image.pixels,
        Encoding::WicPremultiplied,
        &AtomicBool::new(false),
    )?;
    let (stream, size) = encode_bitmap(&wic, &bitmap.bitmap)?;
    let dibv5 = crate::desktop::clipboard_bitmap::encode(&wic, &bitmap.bitmap)?;
    drop(bitmap);
    Ok(crate::desktop::clipboard_bitmap::Payload {
        png: stream_pixels(stream, size)?,
        dibv5,
    })
}

fn raw_bitmap(
    width: u32,
    height: u32,
    pixels: &crate::pixels::Pixels,
    encoding: Encoding,
    cancel: &AtomicBool,
) -> Result<(IWICImagingFactory, ComposedImage)> {
    check(cancel)?;
    if checked_image_bytes(width, height) != Some(pixels.len()) {
        return Err(Error::new(
            windows::Win32::Foundation::E_INVALIDARG,
            "Invalid raw image dimensions",
        ));
    }
    // WIC copies input pixels; charge shared budgets separately instead of treating this memory as zero-copy.
    let bitmap_lease = crate::pixels::reserve(pixels.len()).ok_or_else(|| {
        Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "Raw PNG bitmap budget exceeded",
        )
    })?;
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let bitmap = match encoding {
        Encoding::Checkpoint => alpha::bitmap(&wic, width, height, pixels, cancel)?,
        Encoding::WicPremultiplied | Encoding::Straight => {
            let format = match encoding {
                Encoding::WicPremultiplied => &GUID_WICPixelFormat32bppPBGRA,
                _ => &GUID_WICPixelFormat32bppBGRA,
            };
            unsafe { wic.CreateBitmapFromMemory(width, height, format, width * 4, pixels)? }
        }
    };
    check(cancel)?;
    Ok((
        wic,
        ComposedImage {
            bitmap,
            _lease: bitmap_lease,
        },
    ))
}
fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::new(
            windows::Win32::Foundation::E_ABORT,
            "Raw PNG encoding cancelled",
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_raw_clipboard_formats_share_colors_and_alpha() {
        let _apartment = Apartment::new().unwrap();
        let image = Image {
            width: 2,
            height: 1,
            pixels: crate::pixels::Pixels::from_reserved(
                vec![0, 0, 128, 128, 0, 0, 0, 0],
                crate::pixels::reserve(8).unwrap(),
            ),
        };
        let payload = clipboard_raw(&image).unwrap();
        assert_eq!(&payload.dibv5[124..], &[0, 0, 255, 128, 0, 0, 0, 0]);
        assert_eq!(&*decode_png(payload.png.to_vec()).pixels, &*image.pixels);
    }
    #[test]
    fn raw_png_preserves_dimensions_alpha_and_pixel_order_without_compositing() {
        let _apartment = Apartment::new().unwrap();
        let source = Image {
            width: 2,
            height: 2,
            pixels: vec![0, 0, 255, 255, 0, 255, 0, 255, 64, 0, 0, 128, 0, 0, 0, 0].into(),
        };
        let before = source.pixels.clone();
        let png = png_raw(&source, &AtomicBool::new(false)).unwrap();
        let restored = super::super::tests::decode_png(png.as_ref().to_vec());
        assert_eq!((restored.width, restored.height), (2, 2));
        assert_eq!(restored.pixels.as_ref(), before.as_ref());
        assert!(source.pixels.same_storage(&before));
    }
    #[test]
    fn cancellation_and_invalid_geometry_fail_before_encoding() {
        let source = Image {
            width: 1,
            height: 1,
            pixels: vec![255; 4].into(),
        };
        let bad = Image {
            width: 2,
            ..source.clone()
        };
        for encode in [png_raw, png_checkpoint] {
            assert_eq!(
                encode(&source, &AtomicBool::new(true)).unwrap_err().code(),
                windows::Win32::Foundation::E_ABORT
            );
            assert_eq!(
                encode(&bad, &AtomicBool::new(false)).unwrap_err().code(),
                windows::Win32::Foundation::E_INVALIDARG
            );
        }
    }
}
