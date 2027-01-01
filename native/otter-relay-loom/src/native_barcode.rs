//! Unified offline QR/barcode decoder backed by locked `rxing = 0.9.4`.
//! Strictly budgeted via `otter_core::pixels::reserve` with hard downscale safeguards so 8K
//! captures never stall or OOM. Decoded strings are pure inert data — never executed or opened.
use otter_core::native_ocr_codes::DecodedCode;
use rxing::{
    common::{GlobalHistogramBinarizer, HybridBinarizer},
    BarcodeFormat, BinaryBitmap, DecodeHints, Luma8Source, MultiFormatReader, RXingResult,
};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

use otter_media::native_barcode::build_luma;
const MAX_CODES: usize = 16;
const MAX_TEXT_BYTES: usize = 8192;

fn barcode_hints() -> DecodeHints {
    let mut formats = HashSet::new();
    for fmt in [
        BarcodeFormat::QR_CODE,
        BarcodeFormat::DATA_MATRIX,
        BarcodeFormat::PDF_417,
    ] {
        formats.insert(fmt);
    }
    DecodeHints {
        PossibleFormats: Some(formats),
        TryHarder: Some(true),
        CharacterSet: Some("UTF-8".into()),
        ..Default::default()
    }
}

fn read_matrix<B: rxing::Binarizer>(
    bitmap: &mut BinaryBitmap<B>,
    hints: &DecodeHints,
) -> Vec<RXingResult> {
    #[cfg(feature = "barcode-multiple")]
    {
        use rxing::multi::{GenericMultipleBarcodeReader, MultipleBarcodeReader};
        GenericMultipleBarcodeReader::new(MultiFormatReader::default())
            .decode_multiple_with_hints(bitmap, hints)
            .unwrap_or_default()
    }
    #[cfg(not(feature = "barcode-multiple"))]
    {
        use rxing::Reader;
        MultiFormatReader::default()
            .decode_with_hints(bitmap, hints)
            .into_iter()
            .collect()
    }
}

fn result_bounds(res: &RXingResult, sx: f32, sy: f32, src_w: u32, src_h: u32) -> Option<[f32; 4]> {
    let pts = res.getPoints();
    if pts.is_empty() {
        return None;
    }
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in pts {
        if p.x.is_finite() && p.y.is_finite() {
            min_x = min_x.min(p.x * sx);
            min_y = min_y.min(p.y * sy);
            max_x = max_x.max(p.x * sx);
            max_y = max_y.max(p.y * sy);
        }
    }
    if !min_x.is_finite() || !min_y.is_finite() {
        return None;
    }
    let pad = 6.0;
    let x0 = (min_x - pad).clamp(0.0, src_w as f32);
    let y0 = (min_y - pad).clamp(0.0, src_h as f32);
    let x1 = (max_x + pad).clamp(x0, src_w as f32);
    let y1 = (max_y + pad).clamp(y0, src_h as f32);
    let (w, h) = (x1 - x0, y1 - y0);
    (w > 0.0 && h > 0.0).then_some([x0, y0, w, h])
}

// Recursive crops may decode one symbol more than once, but a preview and its thumbnail are
// independent hit targets even if their payloads match. Only plain-text copy deduplicates values.
fn same_location(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> bool {
    let (Some([x, y, w, h]), Some([x2, y2, w2, h2])) = (a, b) else {
        // Without geometry we cannot establish a second target; prefer the located result.
        return true;
    };
    let overlap_w = ((x + w).min(x2 + w2) - x.max(x2)).max(0.0);
    let overlap_h = ((y + h).min(y2 + h2) - y.max(y2)).max(0.0);
    overlap_w * overlap_h >= 0.5 * (w * h).min(w2 * h2)
}

fn push_results(
    results: Vec<RXingResult>,
    sx: f32,
    sy: f32,
    src_w: u32,
    src_h: u32,
    out: &mut Vec<DecodedCode>,
) {
    for res in results {
        if out.len() >= MAX_CODES {
            break;
        }
        let text = res.getText();
        if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES {
            continue;
        }
        let format = format!("{:?}", res.getBarcodeFormat());
        let bounds = result_bounds(&res, sx, sy, src_w, src_h);
        if let Some(existing) = out
            .iter_mut()
            .find(|c| c.format == format && c.text == text && same_location(c.bounds, bounds))
        {
            existing.bounds = existing.bounds.or(bounds);
            continue;
        }
        out.push(DecodedCode {
            format,
            text: text.to_owned(),
            bounds,
        });
    }
}

/// Decode QR codes and common 1D/2D barcodes from a PBGRA buffer inside a bounded pixel budget.
pub fn decode_codes(
    width: u32,
    height: u32,
    pbgra: &[u8],
    cancel: &AtomicBool,
) -> Vec<DecodedCode> {
    try_decode_codes(width, height, pbgra, cancel).unwrap_or_default()
}
pub fn try_decode_codes(
    width: u32,
    height: u32,
    pbgra: &[u8],
    cancel: &AtomicBool,
) -> Option<Vec<DecodedCode>> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let (dw, dh, luma, _lease) = build_luma(width, height, pbgra, cancel)?;
    let sx = width as f32 / dw as f32;
    let sy = height as f32 / dh as f32;
    let hints = barcode_hints();
    let mut out = Vec::new();
    otter_media::native_barcode::linear(
        &luma,
        dw as usize,
        dh as usize,
        [sx, sy],
        cancel,
        &mut out,
    );

    if cancel.load(Ordering::Acquire) {
        return None;
    }
    {
        let source = Luma8Source::new_with_slice(&luma, dw, dh).ok()?;
        let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
        push_results(
            read_matrix(&mut bitmap, &hints),
            sx,
            sy,
            width,
            height,
            &mut out,
        );
    }
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    if !out.is_empty() {
        return Some(out);
    }

    // Retry with a single global threshold on uneven small symbols.
    {
        let source = Luma8Source::new_with_slice(&luma, dw, dh).ok()?;
        let mut bitmap = BinaryBitmap::new(GlobalHistogramBinarizer::new(source));
        push_results(
            read_matrix(&mut bitmap, &hints),
            sx,
            sy,
            width,
            height,
            &mut out,
        );
    }
    (!cancel.load(Ordering::Acquire)).then_some(out)
}

/// Convenience helper for Quick Access QR badge scanning using the shared budgeted decoder.
pub fn decode_primary_qr(
    width: u32,
    height: u32,
    pbgra: &[u8],
    cancel: &AtomicBool,
) -> Option<String> {
    decode_codes(width, height, pbgra, cancel)
        .into_iter()
        .find(|c| c.format == "QR_CODE")
        .map(|c| otter_core::native_ocr_codes::inert_text(&c.text).into_owned())
}

#[cfg(any(test, feature = "test-support"))]
#[path = "native_barcode_tests.rs"]
pub mod tests;
