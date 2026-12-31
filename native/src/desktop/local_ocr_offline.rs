//! One offline recognition contract for pin overlays, silent copy and CLI file OCR.
use otter_core::{
    native_ocr_codes::DecodedCode,
    native_ocr_text::{to_attachment_payload, OcrDocument},
};
use otter_media::native_ocr::{recognize_mixed, NativeOcrError};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "local_ocr_formula.rs"]
pub(in crate::desktop) mod formula;
#[path = "local_ocr_highlight.rs"]
mod highlight;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "local_ocr_mixed_tests.rs"]
mod mixed_tests;

pub(in crate::desktop) fn scan(
    width: u32,
    height: u32,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<(OcrDocument, Vec<DecodedCode>), NativeOcrError> {
    // Retiring a ticket is asynchronous. Never overlap an uncancellable native call
    // with its replacement; only workers (never the message pump) wait here.
    static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _slot = SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if cancel.load(Ordering::Acquire) {
        return Err(NativeOcrError::Cancelled);
    }
    let codes = crate::native_barcode::decode_codes(width, height, pixels, cancel);
    if cancel.load(Ordering::Acquire) {
        return Err(NativeOcrError::Cancelled);
    }
    let doc = match recognize_mixed(width, height, pixels, prefer_zh, cancel) {
        Ok(mut doc) => {
            // The optional contrast pass shares the offline slot and cancellation
            // token. Never overlap it with the next pin's recognition.
            highlight::recover(&mut doc, pixels, prefer_zh, cancel)?;
            doc
        }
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
    // Group geometry only after recognition (including any recovered low-contrast
    // words). The original OCR evidence and word spans remain authoritative.
    let scene = formula::selection_scene(&doc, pixels);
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
