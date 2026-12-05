//! Diagnostic on the bounded preview carrier before display compositing, not a
//! prediction of final encoded quality or recoverability after compression.
use super::{codec::Format, watermark, Image};
use otter_core::invisible_watermark as iwm;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{Error, Result},
    Win32::Foundation::{E_ABORT, E_OUTOFMEMORY},
};

pub(in crate::desktop) enum Outcome {
    Ready {
        residual: Image,
        psnr: f64,
        hit: Option<iwm::Detection>,
    },
    TooSmall,
    Invalid,
}

pub(super) fn measure(
    image: &Image,
    full: (u32, u32),
    layer: watermark::Layer<'_>,
    format: Format,
    stop: &AtomicBool,
) -> Result<Outcome> {
    let check = || {
        if stop.load(Ordering::Acquire) {
            Err(Error::from(E_ABORT))
        } else {
            Ok(())
        }
    };
    check()?;
    let cfg = &layer.settings.invisible;
    let Ok(payload) = watermark::invisible_payload([full.0, full.1], layer) else {
        return Ok(Outcome::Invalid);
    };
    let algorithm =
        cfg.effective_algorithm(matches!(format, Format::Jpeg(_) | Format::WebpLossy(_)));
    let len = image.pixels.len();
    let _staging = crate::pixels::reserve(len).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
    let mut embedded = image.pixels.to_vec();
    match iwm::embed_bgra(
        &mut embedded,
        image.width,
        image.height,
        &payload,
        algorithm,
        cfg.strength,
        &cfg.key,
    ) {
        Ok(()) => {}
        Err(iwm::Error::ImageTooSmall) => return Ok(Outcome::TooSmall),
        Err(_) => return Ok(Outcome::Invalid),
    }
    check()?;
    let hit = iwm::detect_bgra(&embedded, image.width, image.height, &cfg.key);
    check()?;
    let sum = image
        .pixels
        .iter()
        .zip(&embedded)
        .enumerate()
        .filter(|(i, _)| i % 4 != 3)
        .map(|(_, (a, b))| u64::from(a.abs_diff(*b)).pow(2))
        .sum::<u64>();
    let mse = sum as f64 / (len / 4 * 3) as f64;
    let lease = crate::pixels::reserve(len).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
    let residual = Image {
        width: image.width,
        height: image.height,
        pixels: crate::pixels::Pixels::from_reserved(
            iwm::residual_map_bgra(&image.pixels, &embedded, 32),
            lease,
        ),
    };
    Ok(Outcome::Ready {
        residual,
        psnr: 10. * (255_f64.powi(2) / mse).log10(),
        hit,
    })
}
