//! CLI outputs are composed from the post-mask image. Never treat unavailable OCR as a clean scan.
use super::*;
use crate::desktop::{
    self as d,
    export_image_autosave::{self, archive_file::Staged},
};
use otter_core::cli_protocol::encode_frame;
use otter_core::native_ocr_text::{to_attachment_payload, OcrDocument};

struct PendingFile {
    target: std::sync::Arc<export_image_autosave::Target>,
    staged: Staged,
}
impl PendingFile {
    fn commit_exact(self, name: &Path) -> std::io::Result<()> {
        // The directory path must still identify the object granted on the worker.
        let _pins = self.target.pin_directories()?;
        self.staged.commit_exact(name)
    }
}

pub(in crate::desktop) struct Prepared {
    image: Image,
    origin: POINT,
    sequence: u32,
    file: Option<PendingFile>,
    clipboard: Option<d::clipboard_bitmap::Payload>,
    response: CliResponse,
}
fn prefer_zh() -> bool {
    crate::ui_text::current_language()
        == crate::display_language::DisplayLanguage::SimplifiedChinese
}
fn recognize(
    image: &Image,
    stop: &AtomicBool,
) -> Result<OcrDocument, otter_media::native_ocr::NativeOcrError> {
    otter_media::native_ocr::recognize(image.width, image.height, &image.pixels, prefer_zh(), stop)
}
pub(super) fn ocr_file(image: &Image, stop: &AtomicBool) -> Result<CliResponse, CliResponse> {
    let start = Instant::now();
    let (doc, codes) = d::local_ocr_job::offline::scan(
        image.width,
        image.height,
        &image.pixels,
        prefer_zh(),
        stop,
    )
    .map_err(|e| error("E_OCR_FAILED", e))?;
    let full_text = otter_core::native_ocr_codes::merge_ocr_and_codes_text(&doc.full_text, &codes);
    let mut payload = to_attachment_payload(&doc);
    if payload["incomplete"] != false || doc.lines.iter().any(|l| l.words.len() > 256) {
        return Err(error("E_OCR_INCOMPLETE", "OCR exceeds block budget"));
    }
    let blocks = payload["textBlocks"].take();
    let engine = match (doc.lines.is_empty(), codes.is_empty()) {
        (true, false) => "Barcode (offline)",
        (false, false) => "Windows.Media.Ocr + Barcode (offline)",
        (_, true) => "Windows.Media.Ocr (offline)",
    };
    let mut result = CliResponse::ok_data(
        json!({"engine":engine,"elapsedMs":start.elapsed().as_millis(),
        "fullText":full_text,"sourceWidth":image.width,"sourceHeight":image.height,"textBlocks":blocks,"codes":codes}),
    );
    // Keep full word geometry in the existing API. Only include convenience aliases
    // when they fit the same bounded frame without displacing canonical data.
    if encode_frame(&result).is_ok() {
        let data = result.data.as_mut().unwrap();
        data["text"] = json!(full_text);
        data["blocks"]=Value::Array(doc.lines.iter().map(|line|json!({"text":line.text,"rect":[line.left,line.top,line.width,line.height]})).collect());
        if encode_frame(&result).is_err() {
            let fields = result.data.as_mut().unwrap().as_object_mut().unwrap();
            fields.remove("text");
            fields.remove("blocks");
        }
    }
    Ok(result)
}
fn masked(image: Image, doc: &OcrDocument, stop: &AtomicBool) -> Result<Image, CliResponse> {
    let blocked = || {
        CliResponse::privacy_blocked(
            "A complete local scan is required; review the pin interactively",
        )
    };
    let rects = d::sensitive_review::capture_masks(
        &to_attachment_payload(doc),
        [image.width, image.height],
    )
    .ok_or_else(blocked)?;
    if rects.is_empty() {
        return Ok(image);
    }
    let lease = crate::pixels::reserve(image.pixels.len()).ok_or_else(blocked)?;
    let mut pixels = image.pixels.as_ref().to_vec();
    for (a, b) in rects {
        if stop.load(Ordering::Acquire) {
            return Err(blocked());
        }
        for y in a.y as usize..b.y as usize {
            let row = y * image.width as usize;
            for px in pixels[4 * (row + a.x as usize)..4 * (row + b.x as usize)].chunks_exact_mut(4)
            {
                px.copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    Ok(Image {
        pixels: crate::pixels::Pixels::from_reserved(pixels, lease),
        ..image
    })
}
pub(super) fn prepare(
    r: &CaptureReq,
    mut image: Image,
    origin: POINT,
    sequence: u32,
    stop: &AtomicBool,
) -> Result<Prepared, CliResponse> {
    if r.redact {
        let doc = recognize(&image, stop)
            .map_err(|_| CliResponse::privacy_blocked("Local OCR unavailable for redaction"))?;
        // A scan line or QR finder bounds cannot prove a code has been fully obscured.
        let codes =
            crate::native_barcode::try_decode_codes(image.width, image.height, &image.pixels, stop)
                .ok_or_else(|| CliResponse::privacy_blocked("Code scan unavailable"))?;
        if !codes.is_empty() {
            return Err(CliResponse::privacy_blocked(
                "Review decoded symbols interactively",
            ));
        }
        image = masked(image, &doc, stop)?;
    }
    let text = if r.ocr {
        d::silent_ocr_job::default_native_ocr(&image, prefer_zh(), stop)
            .map_err(|e| error("E_OCR_FAILED", e))?
    } else {
        None
    };
    let destination = if r.quick_access {
        "quick-access"
    } else if r.out.is_some() {
        "file"
    } else if r.copy {
        "clipboard"
    } else if r.ocr {
        "ocr"
    } else {
        "pin"
    };
    let chars = r.ocr.then(|| text.as_deref().unwrap_or("").chars().count());
    let response = CliResponse::ok_data(
        json!({"mode":r.mode,"width":image.width,"height":image.height,"destination":destination,
        "out":r.out,"outPath":r.out,"ocrText":text,"ocrChars":chars}),
    );
    encode_frame(&response)
        .map_err(|_| error("E_RESPONSE_TOO_LARGE", "Capture result exceeds 16 KiB"))?;
    let clipboard = r
        .copy
        .then(|| d::export::clipboard_raw(&image))
        .transpose()
        .map_err(|e| error("E_COPY_FAILED", e))?;
    let file = if let Some(raw) = &r.out {
        let parent = Path::new(raw)
            .parent()
            .ok_or_else(|| error("E_WRITE_FAILED", "Missing directory"))?;
        let target =
            export_image_autosave::grant(parent).map_err(|e| error("E_WRITE_FAILED", e))?;
        let png = match &clipboard {
            Some(data) => data.png.clone(),
            None => d::export::png_raw(&image, stop).map_err(|e| error("E_WRITE_FAILED", e))?,
        };
        let staged = target
            .begin_file()
            .and_then(|s| s.stage_bytes(&png, stop))
            .map_err(|e| error("E_WRITE_FAILED", e))?;
        Some(PendingFile { target, staged })
    } else {
        None
    };
    Ok(Prepared {
        image,
        origin,
        sequence,
        file,
        clipboard,
        response,
    })
}
pub(super) unsafe fn deliver(
    app: &mut Application,
    visible: bool,
    r: CaptureReq,
    p: Prepared,
) -> Result<CliResponse, CliResponse> {
    let host = app
        .documents
        .iter()
        .find(|d| d.is_alive())
        .ok_or_else(|| error("E_NO_HOST", "No live host"))?;
    if r.quick_access
        && !host
            .state
            .capture_history
            .borrow()
            .has_capacity(d::capture_history_ui::CaptureLane::QuickAccess)
    {
        return Err(error(
            "E_HISTORY_BUSY",
            crate::ui_text::text("capture-history-busy"),
        ));
    }
    if let (Some(staged), Some(path)) = (p.file, r.out.as_ref()) {
        let name = Path::new(path)
            .file_name()
            .ok_or_else(|| error("E_WRITE_FAILED", "Missing filename"))?;
        staged
            .commit_exact(Path::new(name))
            .map_err(|e| error("E_WRITE_FAILED", e))?;
    }
    if let Some(payload) = p.clipboard {
        let fail = |e| error("E_COPY_FAILED", e);
        match d::clipboard::copy_formats_checked(
            host.window.0,
            &payload,
            &[],
            Some(p.sequence),
            &mut None,
        )
        .map_err(fail)?
        {
            d::clipboard::Attempt::Busy(e) => return Err(fail(e)),
            d::clipboard::Attempt::Finished(Some(_)) => {}
            d::clipboard::Attempt::Finished(None) => {
                return Err(error("E_COPY_FAILED", "Clipboard ownership changed"))
            }
        }
    }
    let last = if r.mode == CaptureMode::Region {
        d::capture_monitors::remember(p.origin, p.image.width, p.image.height)
    } else {
        None
    };
    if r.quick_access {
        super::check_policy(&r, host.state.force_redaction())?;
        d::quick_access_dock::enqueue(host.window.0, &host.state, p.image, p.origin, None, None)
            .map_err(|e| error("E_QUICK_ACCESS_FAILED", e))?;
    } else if r.out.is_none() && !r.copy && !r.ocr {
        let fail = |e| error("E_PIN_FAILED", e);
        let mut doc = PreparedDocument::from_image(p.image, true).map_err(fail)?;
        doc.capture_origin = Some(p.origin);
        doc.ordinary_region = last;
        let index = app.documents.len();
        app.add_prepared(vec![doc], visible).map_err(fail)?;
        if app.documents.get(index).is_none_or(|doc| !doc.is_alive()) {
            return Err(error("E_PIN_FAILED", "Pin admission cancelled"));
        }
        return Ok(p.response);
    }
    if let Some(last) = last {
        host.state.capture_history.borrow_mut().record_region(last);
    }
    Ok(p.response)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "otter_cli_output_tests.rs"]
mod tests;
