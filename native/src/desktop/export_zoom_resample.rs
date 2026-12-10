//! Clip the source before WIC scaling; hidden pixels never expand the output allocation.
use super::*;
pub(super) fn visible(
    wic: &IWICImagingFactory,
    image: &Image,
    layout: &mut source_resolution::Layout,
    stop: &AtomicBool,
) -> Result<Option<Image>> {
    check(stop)?;
    let p = match layout.sampling {
        Sampling::Empty => return Ok(None),
        Sampling::Region(p) => p,
        Sampling::Full => Projection {
            source: Rect {
                x: 0.,
                y: 0.,
                width: image.width as f64,
                height: image.height as f64,
            },
            target: Rect {
                x: layout.base.left as f64,
                y: layout.base.top as f64,
                width: (layout.base.right - layout.base.left) as f64,
                height: (layout.base.bottom - layout.base.top) as f64,
            },
        },
    };
    let v = layout.visible;
    let left = v.x.max(p.target.x);
    let top = v.y.max(p.target.y);
    let right = (v.x + v.width).min(p.target.x + p.target.width);
    let bottom = (v.y + v.height).min(p.target.y + p.target.height);
    if right <= left || bottom <= top {
        layout.sampling = Sampling::Empty;
        return Ok(None);
    }
    let dx = p.source.width / p.target.width;
    let dy = p.source.height / p.target.height;
    // The integer envelope preserves fractional crop coordinates in the final D2D mapping.
    let x = (p.source.x + (left - p.target.x) * dx).floor().max(0.) as i32;
    let y = (p.source.y + (top - p.target.y) * dy).floor().max(0.) as i32;
    let r = (p.source.x + (right - p.target.x) * dx)
        .ceil()
        .min(image.width as f64) as i32;
    let b = (p.source.y + (bottom - p.target.y) * dy)
        .ceil()
        .min(image.height as f64) as i32;
    let clip = WICRect {
        X: x,
        Y: y,
        Width: r - x,
        Height: b - y,
    };
    if clip.Width <= 0 || clip.Height <= 0 {
        return Err(Error::new(E_INVALIDARG, "Invalid scaled source slice"));
    }
    let target = Rect {
        x: p.target.x + (x as f64 - p.source.x) / dx,
        y: p.target.y + (y as f64 - p.source.y) / dy,
        width: clip.Width as f64 / dx,
        height: clip.Height as f64 / dy,
    };
    let size = (
        (target.width * layout.output.0 as f64 / v.width)
            .ceil()
            .clamp(1., layout.output.0 as f64) as u32,
        (target.height * layout.output.1 as f64 / v.height)
            .ceil()
            .clamp(1., layout.output.1 as f64) as u32,
    );
    let scaled = scale(wic, image, clip, size, stop)?;
    layout.sampling = Sampling::Region(Projection {
        source: Rect {
            x: 0.,
            y: 0.,
            width: size.0 as f64,
            height: size.1 as f64,
        },
        target,
    });
    layout.interpolation = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
    Ok(Some(scaled))
}
fn scale(
    wic: &IWICImagingFactory,
    image: &Image,
    clip: WICRect,
    size: (u32, u32),
    stop: &AtomicBool,
) -> Result<Image> {
    if size.0 > 8192 || size.1 > 8192 || u64::from(size.0) * u64::from(size.1) > 32_000_000 {
        return Err(Error::new(
            E_INVALIDARG,
            "Scaled base exceeds output budget",
        ));
    }
    let n = checked_image_bytes(size.0, size.1).ok_or_else(|| Error::from(E_INVALIDARG))?;
    let lease = crate::pixels::reserve(n)
        .ok_or_else(|| Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
    let _scratch = crate::pixels::reserve(image.pixels.len() + n)
        .ok_or_else(|| Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
    unsafe {
        let source = wic.CreateBitmapFromMemory(
            image.width,
            image.height,
            &GUID_WICPixelFormat32bppPBGRA,
            image.width * 4,
            &image.pixels,
        )?;
        let clipped = wic.CreateBitmapClipper()?;
        clipped.Initialize(&source, &clip)?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &clipped,
            size.0,
            size.1,
            if size.0 < clip.Width as u32 || size.1 < clip.Height as u32 {
                WICBitmapInterpolationModeFant
            } else {
                WICBitmapInterpolationModeHighQualityCubic
            },
        )?;
        let mut bytes = vec![0; n];
        let rows = (256 * 1024 / (size.0 * 4)).max(1) as usize;
        for (i, strip) in bytes.chunks_mut(rows * size.0 as usize * 4).enumerate() {
            check(stop)?;
            let r = WICRect {
                X: 0,
                Y: (i * rows) as i32,
                Width: size.0 as i32,
                Height: (strip.len() / (size.0 as usize * 4)) as i32,
            };
            scaler.CopyPixels(&r, size.0 * 4, strip)?;
        }
        Ok(Image {
            width: size.0,
            height: size.1,
            pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
        })
    }
}
