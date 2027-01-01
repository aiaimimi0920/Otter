//! Draw bounded thumbnails on demand, without bitmap/GPU caches.
use crate::image_decode_core::Image;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    FillRect, GetSysColorBrush, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, COLOR_WINDOW,
    DIB_RGB_COLORS, HBRUSH, HDC, SRCCOPY,
};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
/// Process transparency only upon new previews; preserve capture coverage data, and opaque images share original storage directly.
pub fn prepare(image: Image) -> Result<Image, crate::long_capture::Error> {
    prepare_with(image, crate::pixels::reserve)
}
pub fn export_preview(
    image: Image,
    white_matte: bool,
) -> Result<Image, crate::long_capture::Error> {
    composite(image, Some(white_matte), crate::pixels::reserve)
}
fn prepare_with(
    image: Image,
    reserve: impl FnOnce(usize) -> Option<crate::byte_budget::Lease>,
) -> Result<Image, crate::long_capture::Error> {
    composite(image, None, reserve)
}
fn composite(
    mut image: Image,
    export_matte: Option<bool>,
    reserve: impl FnOnce(usize) -> Option<crate::byte_budget::Lease>,
) -> Result<Image, crate::long_capture::Error> {
    use crate::long_capture::Error;
    if image.width == 0 || image.height == 0 || image.width > 384 || image.height > 384 {
        return Err(Error::Dimensions);
    }
    let length = image.width as usize * image.height as usize * 4;
    if image.pixels.len() != length {
        return Err(Error::Pixels);
    }
    if image.pixels.chunks_exact(4).all(|pixel| pixel[3] == 255) {
        return Ok(image);
    }
    // Recording hands us a disposable thumbnail, never the session's coverage.
    // Only overwrite a uniquely owned buffer; shared and export inputs stay intact.
    if export_matte.is_none() {
        if let Some(pixels) = image.pixels.as_mut_unique() {
            apply_matte(pixels, image.width, None);
            return Ok(image);
        }
    }
    let mut lease = reserve(length).ok_or(Error::Budget)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(length)
        .map_err(|_| Error::Budget)?;
    if !lease.grow_to(pixels.capacity()) {
        return Err(Error::Budget);
    }
    pixels.extend_from_slice(&image.pixels);
    apply_matte(&mut pixels, image.width, export_matte);
    Ok(Image {
        width: image.width,
        height: image.height,
        pixels: crate::pixels::Pixels::from_reserved(pixels, lease),
    })
}
fn apply_matte(pixels: &mut [u8], width: u32, export_matte: Option<bool>) {
    for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
        let x = index % width as usize;
        let y = index / width as usize;
        let even = ((x / 8) + (y / 8)).is_multiple_of(2);
        let [b, g, r] = match (export_matte, even) {
            (Some(true), _) => [255; 3],
            (Some(false), _) => [0x24, 0x1c, 0x18],
            (None, true) => [208; 3],
            (None, false) => [168; 3],
        };
        let alpha = u32::from(pixel[3]);
        for (channel, background) in pixel[..3].iter_mut().zip([b, g, r]) {
            let foreground = u32::from(*channel) * export_matte.map_or(alpha, |_| 255);
            *channel = ((foreground + background * (255 - alpha) + 127) / 255).min(255) as u8;
        }
        pixel[3] = 255;
    }
}
pub unsafe fn paint(item: &DRAWITEMSTRUCT, image: Option<&Image>) {
    paint_on(item, image, GetSysColorBrush(COLOR_WINDOW));
}
pub unsafe fn paint_on(item: &DRAWITEMSTRUCT, image: Option<&Image>, background: HBRUSH) {
    FillRect(item.hDC, &item.rcItem, background);
    paint_pixels(item, image);
}

/// Share the integer letterbox transform between painting and pointer hit-testing.
pub fn fitted_rect(stage: RECT, [iw, ih]: [u32; 2]) -> RECT {
    let width = stage.right - stage.left;
    let height = stage.bottom - stage.top;
    let ratio = (width as f64 / iw.max(1) as f64).min(height as f64 / ih.max(1) as f64);
    let w = (iw as f64 * ratio).round().max(1.0) as i32;
    let h = (ih as f64 * ratio).round().max(1.0) as i32;
    let left = stage.left + (width - w) / 2;
    let top = stage.top + (height - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

pub unsafe fn paint_pixels(item: &DRAWITEMSTRUCT, image: Option<&Image>) -> bool {
    let Some(image) = image else {
        return false;
    };
    let width = item.rcItem.right - item.rcItem.left;
    let height = item.rcItem.bottom - item.rcItem.top;
    if width <= 0 || height <= 0 {
        return false;
    }
    let dest = fitted_rect(item.rcItem, [image.width, image.height]);
    paint_stretched(item.hDC, dest, image)
}

/// The panoramic sidecar already computed an exact document projection.
pub unsafe fn paint_stretched(dc: HDC, dest: RECT, image: &Image) -> bool {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: image.width as i32,
            biHeight: -(image.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    StretchDIBits(
        dc,
        dest.left,
        dest.top,
        dest.right - dest.left,
        dest.bottom - dest.top,
        0,
        0,
        image.width as i32,
        image.height as i32,
        Some(image.pixels.as_ptr().cast()),
        &info,
        DIB_RGB_COLORS,
        SRCCOPY,
    ) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(
        width: u32,
        height: u32,
        draw: impl FnOnce(HDC) -> windows::core::Result<()>,
    ) -> windows::core::Result<Image> {
        use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
        let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U { width, height })?;
        draw(dib.dc())?;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        dib.copy_into(&mut pixels)?;
        Ok(Image {
            width,
            height,
            pixels: pixels.into(),
        })
    }

    #[test]
    fn export_preview_composites_premultiplied_pixels_on_dark_or_jpeg_matte() {
        let source = Image {
            width: 9,
            height: 1,
            pixels: [0, 0, 50, 128].repeat(9).into(),
        };
        let dark = export_preview(source.clone(), false).unwrap();
        let jpeg = export_preview(source.clone(), true).unwrap();
        assert_eq!(&dark.pixels[..4], &[18, 14, 62, 255]);
        assert_eq!(&dark.pixels[32..36], &dark.pixels[..4]);
        assert_eq!(&jpeg.pixels[..4], &[127, 127, 177, 255]);
        assert_eq!(&source.pixels[..4], &[0, 0, 50, 128]);
    }

    #[test]
    fn transparent_holes_render_as_checkerboard_without_changing_covered_black_or_source() {
        let mut bytes = vec![0; 16 * 4];
        bytes[3] = 255; // Actual black pixels must not become checkerboards.
        bytes[8..12].copy_from_slice(&[100, 100, 100, 128]);
        let source: crate::pixels::Pixels = bytes.into();
        let image = prepare(Image {
            width: 16,
            height: 1,
            pixels: source.clone(),
        })
        .unwrap();
        assert_eq!(&image.pixels[..4], &[0, 0, 0, 255]);
        assert_eq!(&image.pixels[4..8], &[208, 208, 208, 255]);
        assert_eq!(&image.pixels[8..12], &[154, 154, 154, 255]);
        assert_eq!(&image.pixels[32..36], &[168, 168, 168, 255]);
        assert_eq!(source[7], 0);
        let address = source.as_ptr();
        let unique = prepare_with(
            Image {
                width: 16,
                height: 1,
                pixels: source,
            },
            |_| panic!("unique recording preview must reuse its lease"),
        )
        .unwrap();
        assert_eq!(unique.pixels.as_ptr(), address);
        assert_eq!(unique.pixels, image.pixels);
        let output = synthetic(16, 1, |dc| {
            let item = DRAWITEMSTRUCT {
                hDC: dc,
                rcItem: windows::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 16,
                    bottom: 1,
                },
                ..Default::default()
            };
            unsafe {
                paint(&item, Some(&image));
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(&*output.pixels, &*image.pixels);
    }
    #[test]
    fn opaque_preview_does_not_allocate_and_transparent_copy_obeys_budget() {
        let source: crate::pixels::Pixels = vec![20, 30, 40, 255].into();
        let result = prepare_with(
            Image {
                width: 1,
                height: 1,
                pixels: source.clone(),
            },
            |_| panic!("opaque preview must not reserve"),
        )
        .unwrap();
        assert!(result.pixels.same_storage(&source));
        let budget = crate::byte_budget::Budget::new(3);
        let shared: crate::pixels::Pixels = vec![0; 4].into();
        assert!(matches!(
            prepare_with(
                Image {
                    width: 1,
                    height: 1,
                    pixels: shared.clone()
                },
                |n| budget.reserve(n)
            ),
            Err(crate::long_capture::Error::Budget)
        ));
        assert_eq!(&*shared, &[0; 4]);
        assert_eq!(budget.used(), 0);
        assert!(matches!(
            prepare(Image {
                width: 385,
                height: 1,
                pixels: vec![0; 385 * 4].into()
            }),
            Err(crate::long_capture::Error::Dimensions)
        ));
    }
    #[test]
    fn preview_draws_top_down_bgra_centered_in_memory_dc() {
        let image = Image {
            width: 2,
            height: 2,
            pixels: vec![0, 0, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 0, 0, 255].into(),
        };
        let result = synthetic(8, 4, |dc| {
            let item = DRAWITEMSTRUCT {
                hDC: dc,
                rcItem: windows::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 8,
                    bottom: 4,
                },
                ..Default::default()
            };
            unsafe {
                paint(&item, Some(&image));
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(&result.pixels[8..12], &[0, 0, 255, 255]);
        let last = (3 * 8 + 5) * 4;
        assert_eq!(&result.pixels[last..last + 4], &[255, 0, 0, 255]);
    }
}
