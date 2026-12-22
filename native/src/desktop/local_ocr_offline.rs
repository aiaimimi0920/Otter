//! One offline recognition contract for pin overlays, silent copy and CLI file OCR.
use otter_core::{
    native_ocr_codes::DecodedCode,
    native_ocr_scene::build_surface_scene,
    native_ocr_text::{to_attachment_payload, OcrDocument},
};
use otter_media::native_ocr::{recognize, NativeOcrError};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

pub(in crate::desktop) fn scan(
    width: u32,
    height: u32,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<(OcrDocument, Vec<DecodedCode>), NativeOcrError> {
    let codes = crate::native_barcode::decode_codes(width, height, pixels, cancel);
    if cancel.load(Ordering::Acquire) {
        return Err(NativeOcrError::Cancelled);
    }
    let doc = match recognize(width, height, pixels, prefer_zh, cancel) {
        Ok(doc) => doc,
        Err(NativeOcrError::Cancelled) => return Err(NativeOcrError::Cancelled),
        // Symbols are independent of Windows language-pack availability. Never lose a valid QR-only result.
        Err(_) if !codes.is_empty() && !cancel.load(Ordering::Acquire) => OcrDocument {
            source_width: width,
            source_height: height,
            full_text: String::new(),
            lines: Vec::new(),
        },
        Err(err) => return Err(err),
    };
    Ok((doc, codes))
}

pub(super) fn run_unified_offline(
    width: u32,
    height: u32,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<(OcrDocument, Value, Vec<DecodedCode>), NativeOcrError> {
    let (doc, codes) = scan(width, height, pixels, prefer_zh, cancel)?;
    let mut scene = build_surface_scene(&doc, pixels);
    otter_core::native_ocr_codes::append_codes_to_surface_scene(&mut scene, width, height, &codes);
    Ok((doc, scene, codes))
}

pub(super) fn combined_payload(
    doc: &mut OcrDocument,
    codes: &[otter_core::native_ocr_codes::DecodedCode],
) -> Value {
    // Check OCR line coverage before adding code data: a symbol isn't a missing OCR line.
    let mut payload = to_attachment_payload(doc);
    if !codes.is_empty() {
        doc.full_text =
            otter_core::native_ocr_codes::merge_ocr_and_codes_text(&doc.full_text, codes);
        payload["fullText"] = Value::String(doc.full_text.clone());
        payload["codes"] = otter_core::native_ocr_codes::to_codes_attachment_payload(
            doc.source_width,
            doc.source_height,
            codes,
        )["codes"]
            .take();
    }
    payload
}
