//! Beautification wrapper after composition; background-only processing, without changing internal annotation/crop coordinates.
use crate::{capture_color::SdrFrame, viewport::checked_image_bytes};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{Error, Result},
    Win32::{Foundation::E_INVALIDARG, Graphics::Imaging::IWICBitmap},
};

#[path = "export_beautify_header.rs"]
mod header;
#[path = "export_beautify_style.rs"]
mod style;
pub use header::Header;
pub use style::Settings;

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::new(
            windows::Win32::Foundation::E_ABORT,
            "Beautify cancelled",
        ))
    } else {
        Ok(())
    }
}
fn allocate(size: (u32, u32)) -> Result<(Vec<u8>, crate::byte_budget::Lease)> {
    let count = checked_image_bytes(size.0, size.1)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Beautify output exceeds pixel limits"))?;
    let mut lease = crate::pixels::reserve(count).ok_or_else(|| {
        Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "Beautify pixel budget exhausted",
        )
    })?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).map_err(|_| {
        Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "Cannot allocate beautify pixels",
        )
    })?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "Beautify capacity exceeds budget",
        ));
    }
    bytes.resize(count, 0);
    Ok((bytes, lease))
}

/// Read the committed PBGRA bitmap on the caller's COM thread. No WIC handle escapes.
pub fn apply(bitmap: &IWICBitmap, settings: &Settings, cancel: &AtomicBool) -> Result<SdrFrame> {
    check(cancel)?;
    let (mut width, mut height) = (0, 0);
    unsafe {
        bitmap.GetSize(&mut width, &mut height)?;
    }
    let (mut bytes, lease) = allocate((width, height))?;
    unsafe {
        bitmap.CopyPixels(std::ptr::null(), width * 4, &mut bytes)?;
    }
    let inner = SdrFrame {
        width,
        height,
        pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
    };
    compose(&inner, settings, cancel)
}

// 4x4 subpixel coverage matches native content erasure precision, without promising byte-identical browser edges.
fn coverage(x: u32, y: u32, width: u32, height: u32, radius: f64) -> f64 {
    let r = radius.min(width.min(height) as f64 / 2.0);
    if r <= 0.0
        || ((x as f64) >= r && ((width - x - 1) as f64) >= r)
        || ((y as f64) >= r && ((height - y - 1) as f64) >= r)
    {
        return 1.0;
    }
    let mut hits = 0;
    for sy in 0..4 {
        for sx in 0..4 {
            let px = x as f64 + (sx as f64 + 0.5) / 4.0;
            let py = y as f64 + (sy as f64 + 0.5) / 4.0;
            let cx = px.clamp(r, width as f64 - r);
            let cy = py.clamp(r, height as f64 - r);
            if (px - cx).powi(2) + (py - cy).powi(2) <= r * r {
                hits += 1;
            }
        }
    }
    hits as f64 / 16.0
}

fn shadow(
    inner: &SdrFrame,
    settings: &Settings,
    size: (u32, u32),
    origin: (u32, u32),
    header: u32,
    cancel: &AtomicBool,
) -> Result<Option<crate::pixels::Pixels>> {
    if !settings.shadow {
        return Ok(None);
    }
    let offset = settings.shadow_offset;
    // Bottom-shadow sources may exceed output bounds; retain the complete offset card before convolution/clipping to avoid missing boundary contributions.
    let source_size = (
        size.0,
        size.1
            .checked_add(offset)
            .ok_or_else(|| Error::new(E_INVALIDARG, "Beautify shadow dimensions overflow"))?,
    );
    let (mut bytes, lease) = allocate(source_size)?;
    let card_height = inner.height + header;
    for y in 0..card_height {
        check(cancel)?;
        for x in 0..inner.width {
            let at = (((y + origin.1 + offset) * size.0 + x + origin.0) * 4 + 3) as usize;
            bytes[at] =
                (255.0 * coverage(x, y, inner.width, card_height, settings.radius)).round() as u8;
        }
    }
    let source = crate::pixels::Pixels::from_reserved(bytes, lease);
    // WHATWG Canvas shadows: standard deviation is shadowBlur/2, and shadow-color alpha applies after convolution.
    let sigma = settings.shadow_sigma;
    crate::blur::scaled::region_scaled_atomic(
        &source,
        source_size,
        crate::blur::Region {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        },
        1.0,
        (sigma, sigma),
        cancel,
    )
    .map(Some)
    .map_err(|error| {
        Error::new(
            match error {
                crate::blur::BlurError::Cancelled => windows::Win32::Foundation::E_ABORT,
                crate::blur::BlurError::BudgetExceeded => windows::Win32::Foundation::E_OUTOFMEMORY,
                _ => E_INVALIDARG,
            },
            "Cannot prepare beautify shadow",
        )
    })
}

fn compose(inner: &SdrFrame, settings: &Settings, cancel: &AtomicBool) -> Result<SdrFrame> {
    compose_scaled(inner, settings, 1., cancel)
}

/// Scale frame decoration only; the source is already at the requested resolution.
pub fn compose_scaled(
    inner: &SdrFrame,
    settings: &Settings,
    scale: f64,
    cancel: &AtomicBool,
) -> Result<SdrFrame> {
    check(cancel)?;
    let settings = Settings {
        padding: (settings.padding as f64 * scale).round() as u32,
        radius: settings.radius * scale,
        shadow_sigma: settings.shadow_sigma * scale as f32,
        shadow_offset: (settings.shadow_offset as f64 * scale).round() as u32,
        ..*settings
    };
    let header = (settings.header.height() as f64 * scale).round() as u32;
    if checked_image_bytes(inner.width, inner.height) != Some(inner.pixels.len()) {
        return Err(Error::new(E_INVALIDARG, "Invalid beautify source"));
    }
    let canvas = if settings.auto_balance {
        let offset = otter_core::beautify_balance::compute_balance_offset(
            &inner.pixels,
            inner.width,
            inner.height,
            settings.padding,
        );
        otter_core::beautify_balance::fit_balanced(
            (inner.width, inner.height),
            settings.padding,
            header,
            settings.ratio,
            offset,
        )
    } else {
        otter_core::beautify_layout::Canvas::fit(
            (inner.width, inner.height),
            settings.padding,
            header,
            settings.ratio,
        )
    }
    .ok_or_else(|| Error::new(E_INVALIDARG, "Beautify dimensions exceed pixel limits"))?;
    let (width, height) = (canvas.width, canvas.height);
    let (mut bytes, lease) = allocate((width, height))?;
    let shadow = shadow(
        inner,
        &settings,
        (width, height),
        (canvas.left, canvas.top - header),
        header,
        cancel,
    )?;
    let backdrop = if settings.adaptive && !settings.transparent {
        Some(
            crate::beautify_backdrop::Backdrop::prepare(
                &inner.pixels,
                (inner.width, inner.height),
                (width, height),
                crate::blur::cancel_check(cancel),
            )
            .map_err(|error| {
                Error::new(
                    match error {
                        crate::blur::BlurError::Cancelled => windows::Win32::Foundation::E_ABORT,
                        crate::blur::BlurError::BudgetExceeded => {
                            windows::Win32::Foundation::E_OUTOFMEMORY
                        }
                        _ => E_INVALIDARG,
                    },
                    "Cannot prepare adaptive beautify backdrop",
                )
            })?,
        )
    } else {
        None
    };
    let denominator = (width as f64).powi(2) + (height as f64).powi(2);
    let bar_top = canvas.top - header;
    let card_h = inner.height + header;
    for y in 0..height {
        check(cancel)?;
        let in_inner_y = y >= canvas.top && y - canvas.top < inner.height;
        let in_bar_y = (bar_top..canvas.top).contains(&y);
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            let in_card_x = x >= canvas.left && x - canvas.left < inner.width;
            if in_card_x && in_inner_y {
                let (ix, iy) = (x - canvas.left, y - canvas.top);
                let from = ((iy * inner.width + ix) * 4) as usize;
                let cover = coverage(ix, iy + header, inner.width, card_h, settings.radius);
                // Fast path: interior pixels fully covered by an opaque screenshot pixel completely
                // occlude the backdrop, gradient, and drop shadow — skip all background sampling.
                if cover == 1.0 && inner.pixels[from + 3] == 255 {
                    bytes[at..at + 4].copy_from_slice(&inner.pixels[from..from + 4]);
                    continue;
                }
            }
            let shade = shadow.as_ref().map_or(1.0, |pixels| {
                1.0 - pixels[at + 3] as f64 / 255.0 * settings.strength
            });
            if settings.transparent {
                bytes[at..at + 3].fill(0);
                bytes[at + 3] = (255. * (1. - shade)).round() as u8;
            } else if let Some(backdrop) = &backdrop {
                let rgb = backdrop.sample_rgb(x, y, (width, height));
                for channel in 0..3 {
                    let index = 2 - channel;
                    bytes[at + channel] = (f64::from(rgb[index]) * shade).round() as u8;
                }
                bytes[at + 3] = 255;
            } else {
                let t = (((x as f64 + 0.5) * width as f64 + (y as f64 + 0.5) * height as f64)
                    / denominator)
                    .clamp(0.0, 1.0);
                for channel in 0..3 {
                    let index = 2 - channel; // CSS RGB to premultiplied BGRA; the background is always opaque.
                    bytes[at + channel] = ((settings.colors.0[index] as f64 * (1.0 - t)
                        + settings.colors.1[index] as f64 * t)
                        * shade)
                        .round() as u8;
                }
                bytes[at + 3] = 255;
            }
            if in_card_x && in_bar_y {
                let (hx, hy) = (x - canvas.left, y - bar_top);
                let cover = coverage(hx, hy, inner.width, card_h, settings.radius);
                let color = settings.header.pixel(
                    (inner.width as f64 / scale).round() as u32,
                    (hx as f64 / scale) as u32,
                    (hy as f64 / scale) as u32,
                );
                for channel in 0..4 {
                    let c = color.get(channel).copied().unwrap_or(255);
                    bytes[at + channel] = (f64::from(c) * cover
                        + f64::from(bytes[at + channel]) * (1. - cover))
                        .round() as u8;
                }
            }
            if in_card_x && in_inner_y {
                let ix = x - canvas.left;
                let iy = y - canvas.top;
                let from = ((iy * inner.width + ix) * 4) as usize;
                let cover = coverage(ix, iy + header, inner.width, card_h, settings.radius);
                if settings.transparent {
                    for channel in 0..4 {
                        let background = f64::from(bytes[at + channel]);
                        let alpha = inner.pixels[from + 3] as f64 / 255.0 * cover;
                        bytes[at + channel] = (inner.pixels[from + channel] as f64 * cover
                            + background * (1. - alpha))
                            .round() as u8;
                    }
                    continue;
                }
                for channel in 0..3 {
                    // Perform white-card fill and rounded-clipped image drawing separately, preserving edge semantics from two coverage passes.
                    let card = 255.0 * cover + bytes[at + channel] as f64 * (1.0 - cover);
                    let alpha = inner.pixels[from + 3] as f64 / 255.0 * cover;
                    bytes[at + channel] = (inner.pixels[from + channel] as f64 * cover
                        + card * (1.0 - alpha))
                        .round() as u8;
                }
            }
        }
    }
    check(cancel)?;
    Ok(SdrFrame {
        width,
        height,
        pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
    })
}

#[cfg(test)]
#[path = "export_beautify_adaptive_tests.rs"]
mod adaptive_tests;
#[cfg(test)]
#[path = "export_beautify_tests.rs"]
mod tests;
