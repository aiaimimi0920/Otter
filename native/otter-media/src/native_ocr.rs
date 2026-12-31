//! Zero-install offline Windows Runtime OCR backend (`Windows.Media.Ocr`).
//! Must run off the Win32 UI STA thread; owns bounded MTA COM initialization, language pack selection,
//! tiled oversized handling, and coordinate remapping back to source pixels.
use otter_core::native_ocr_text::{
    join_line_words_with_spans, map_rect_to_source, materialize_band, plan_steps, LineBox,
    OcrDocument, WordBox, DEFAULT_MAX_DIM,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};
use windows::{
    core::HSTRING,
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::{
            Com::CoIncrementMTAUsage,
            WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
        },
    },
};

#[path = "native_ocr_mixed.rs"]
mod mixed;
pub use mixed::recognize_mixed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeOcrError {
    Cancelled,
    NoLanguagePack,
    InvalidGeometry,
    Engine(String),
}

impl std::fmt::Display for NativeOcrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Native OCR cancelled"),
            Self::NoLanguagePack => f.write_str("No Windows OCR language pack installed"),
            Self::InvalidGeometry => f.write_str("Invalid image geometry for native OCR"),
            Self::Engine(msg) => f.write_str(msg),
        }
    }
}

/// Keep the process MTA alive once WinRT OCR factories are cached by `windows-rs`'s global
/// `FactoryCache`; otherwise short-lived worker teardown unloads `Windows.Media.Ocr.dll` and
/// turns cached activation factories into dangling pointers on subsequent calls.
fn pin_process_mta() -> Result<(), NativeOcrError> {
    static PINNED: OnceLock<Result<(), String>> = OnceLock::new();
    PINNED
        .get_or_init(|| {
            unsafe { CoIncrementMTAUsage() }
                .map(|_| ())
                .map_err(|e| format!("CoIncrementMTAUsage failed: {e}"))
        })
        .clone()
        .map_err(NativeOcrError::Engine)
}

struct MtaGuard(bool);

impl MtaGuard {
    fn enter() -> Result<Self, NativeOcrError> {
        pin_process_mta()?;
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(err) if err.code() == RPC_E_CHANGED_MODE => Ok(Self(false)),
            Err(err) => Err(NativeOcrError::Engine(format!(
                "RoInitialize failed: {err}"
            ))),
        }
    }
}

impl Drop for MtaGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}

pub fn available_languages() -> Vec<String> {
    let Ok(_com) = MtaGuard::enter() else {
        return Vec::new();
    };
    let Ok(list) = OcrEngine::AvailableRecognizerLanguages() else {
        return Vec::new();
    };
    let mut tags = Vec::new();
    let count = list.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(lang) = list.GetAt(i) {
            if let Ok(tag) = lang.LanguageTag() {
                tags.push(tag.to_string_lossy());
            }
        }
    }
    tags
}

fn select_engine(prefer_zh: bool) -> Result<OcrEngine, NativeOcrError> {
    let list = OcrEngine::AvailableRecognizerLanguages()
        .map_err(|e| NativeOcrError::Engine(e.to_string()))?;
    let count = list.Size().unwrap_or(0);
    if count == 0 {
        return Err(NativeOcrError::NoLanguagePack);
    }
    let mut installed = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(lang) = list.GetAt(i) {
            if let Ok(tag) = lang.LanguageTag() {
                installed.push((tag.to_string_lossy(), lang));
            }
        }
    }
    if installed.is_empty() {
        return Err(NativeOcrError::NoLanguagePack);
    }
    // Prefer a zh-Hans recognizer when Chinese UI is active (zh-Hans handles both CJK and ASCII).
    let preferred_prefixes: &[&str] = if prefer_zh {
        &["zh-hans", "zh-cn", "zh-", "en-us", "en"]
    } else {
        &[]
    };
    for prefix in preferred_prefixes {
        if let Some((_, lang)) = installed
            .iter()
            .find(|(tag, _)| tag.to_ascii_lowercase().starts_with(prefix))
        {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(lang) {
                return Ok(engine);
            }
        }
    }
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    for (tag, _) in &installed {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok(engine);
            }
        }
    }
    Err(NativeOcrError::NoLanguagePack)
}

fn bitmap_from_bgra(
    width: u32,
    height: u32,
    bytes: &[u8],
) -> Result<SoftwareBitmap, NativeOcrError> {
    let writer = DataWriter::new().map_err(|e| NativeOcrError::Engine(e.to_string()))?;
    writer
        .WriteBytes(bytes)
        .map_err(|e| NativeOcrError::Engine(e.to_string()))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| NativeOcrError::Engine(e.to_string()))?;
    SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )
    .map_err(|e| NativeOcrError::Engine(e.to_string()))
}

// WinRT cancellation is cooperative. Keep the bitmap and the worker slot until the
// operation reaches a terminal state, even when Cancel races normal completion.
fn await_recognition<T>(
    cancel: &AtomicBool,
    mut status: impl FnMut() -> windows::core::Result<i32>,
    request_cancel: impl FnOnce() -> windows::core::Result<()>,
    result: impl FnOnce() -> windows::core::Result<T>,
    mut wait: impl FnMut(),
) -> Result<T, NativeOcrError> {
    let engine_error = |e: windows::core::Error| NativeOcrError::Engine(e.to_string());
    let mut request = Some(request_cancel);
    loop {
        let state = status().map_err(engine_error)?;
        if state != 0 {
            // AsyncStatus::Started
            if state == 2 || request.is_none() || cancel.load(Ordering::Acquire) {
                return Err(NativeOcrError::Cancelled);
            }
            return result().map_err(engine_error);
        }
        if cancel.load(Ordering::Acquire) {
            if let Some(send) = request.take() {
                // A provider can reject cancellation; still drain that same operation.
                let _ = send();
            }
        }
        wait();
    }
}

pub fn recognize(
    width: u32,
    height: u32,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<OcrDocument, NativeOcrError> {
    recognize_impl(width, height, pixels, prefer_zh, cancel, false)
}

fn recognize_impl(
    width: u32,
    height: u32,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
    mixed: bool,
) -> Result<OcrDocument, NativeOcrError> {
    if cancel.load(Ordering::Acquire) {
        return Err(NativeOcrError::Cancelled);
    }
    if width == 0
        || height == 0
        || otter_core::viewport::checked_image_bytes(width, height) != Some(pixels.len())
    {
        return Err(NativeOcrError::InvalidGeometry);
    }
    let _com = MtaGuard::enter()?;
    // Language enumeration is synchronous and STA-safe. The recognition
    // poll loop must never wait without pumping an STA's message queue.
    if !_com.0 {
        return Err(NativeOcrError::Engine("OCR requires an MTA worker".into()));
    }
    let engine = select_engine(prefer_zh)?;
    let scan = |engine: &OcrEngine| read_engine(engine, width, height, pixels, cancel);
    let mut doc = scan(&engine)?;
    if mixed {
        mixed::supplement(&mut doc, &engine, cancel, scan)?;
    }
    Ok(doc)
}

fn read_engine(
    engine: &OcrEngine,
    width: u32,
    height: u32,
    pixels: &[u8],
    cancel: &AtomicBool,
) -> Result<OcrDocument, NativeOcrError> {
    let max_dim = OcrEngine::MaxImageDimension()
        .unwrap_or(DEFAULT_MAX_DIM)
        .clamp(256, DEFAULT_MAX_DIM);
    let steps =
        plan_steps(width, height, pixels, max_dim).ok_or(NativeOcrError::InvalidGeometry)?;
    let mut lines = Vec::new();
    let mut full_lines = Vec::new();
    for step in steps {
        if cancel.load(Ordering::Acquire) {
            return Err(NativeOcrError::Cancelled);
        }
        let (bw, bh, buf) =
            materialize_band(width, height, pixels, step).ok_or(NativeOcrError::InvalidGeometry)?;
        let bitmap = bitmap_from_bgra(bw, bh, &buf)?;
        if cancel.load(Ordering::Acquire) {
            return Err(NativeOcrError::Cancelled);
        }
        let op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| NativeOcrError::Engine(e.to_string()))?;
        let result = await_recognition(
            cancel,
            || op.Status().map(|s| s.0),
            || op.Cancel(),
            || op.GetResults(),
            || std::thread::sleep(std::time::Duration::from_millis(10)),
        )?;
        let raw_lines = result
            .Lines()
            .map_err(|e| NativeOcrError::Engine(e.to_string()))?;
        let engine_error = |e: windows::core::Error| NativeOcrError::Engine(e.to_string());
        let line_count = raw_lines.Size().map_err(engine_error)?;
        for li in 0..line_count {
            if cancel.load(Ordering::Acquire) {
                return Err(NativeOcrError::Cancelled);
            }
            let line = raw_lines.GetAt(li).map_err(engine_error)?;
            let words = line.Words().map_err(engine_error)?;
            let word_count = words.Size().map_err(engine_error)?;
            let mut texts = Vec::with_capacity(word_count as usize);
            let mut raw_rects = Vec::with_capacity(word_count as usize);
            let mut bounds: Option<[f64; 4]> = None;
            for wi in 0..word_count {
                let word = words.GetAt(wi).map_err(engine_error)?;
                texts.push(word.Text().map_err(engine_error)?.to_string_lossy());
                let r = word.BoundingRect().map_err(engine_error)?;
                let rect = [
                    f64::from(r.X),
                    f64::from(r.Y),
                    f64::from(r.Width),
                    f64::from(r.Height),
                ];
                raw_rects.push(rect);
                let cur = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
                bounds = Some(match bounds {
                    Some([x0, y0, x1, y1]) => [
                        x0.min(cur[0]),
                        y0.min(cur[1]),
                        x1.max(cur[2]),
                        y1.max(cur[3]),
                    ],
                    None => cur,
                });
            }
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            let (text, spans) = join_line_words_with_spans(&refs);
            if text.is_empty() {
                continue;
            }
            full_lines.push(text.clone());
            if let Some([x0, y0, x1, y1]) = bounds {
                if let Some([left, top, w, h]) =
                    map_rect_to_source([x0, y0, x1 - x0, y1 - y0], step, width, height)
                {
                    let mut word_boxes = Vec::with_capacity(spans.len());
                    for (span, rect) in spans.into_iter().zip(raw_rects.into_iter()) {
                        if let (Some((byte_start, byte_end)), Some([wl, wt, ww, wh])) =
                            (span, map_rect_to_source(rect, step, width, height))
                        {
                            word_boxes.push(WordBox {
                                byte_start,
                                byte_end,
                                left: wl,
                                top: wt,
                                width: ww,
                                height: wh,
                            });
                        }
                    }
                    lines.push(LineBox {
                        text,
                        left,
                        top,
                        width: w,
                        height: h,
                        words: word_boxes,
                    });
                }
            }
        }
    }
    Ok(OcrDocument {
        source_width: width,
        source_height: height,
        full_text: full_lines.join("\n"),
        lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        core::w,
        Win32::{
            Foundation::{COLORREF, RECT},
            Graphics::Gdi::*,
        },
    };

    #[test]
    fn native_ocr_cancels_once_drains_started_and_suppresses_late_completion() {
        for states in [&[0, 0, 0, 2][..], &[0, 0, 1], &[0, 1]] {
            let cancel = AtomicBool::new(false);
            let mut sequence = states.iter();
            let mut requests = 0;
            let result: Result<(), _> = await_recognition(
                &cancel,
                || Ok(*sequence.next().unwrap()),
                || {
                    requests += 1;
                    Ok(())
                },
                || panic!("published after cancellation"),
                || cancel.store(true, Ordering::Release),
            );
            assert_eq!(result, Err(NativeOcrError::Cancelled));
            assert_eq!(requests, usize::from(states.len() > 2));
            assert!(sequence.next().is_none());
        }
    }

    #[test]
    fn native_ocr_running_operation_is_cancelled_on_its_mta() {
        if available_languages().is_empty() {
            return;
        }
        let _com = MtaGuard::enter().unwrap();
        let bitmap =
            bitmap_from_bgra(1024, 1024, &render_sample_bgra("OTTER", 1024, 1024)).unwrap();
        let op = select_engine(false)
            .unwrap()
            .RecognizeAsync(&bitmap)
            .unwrap();
        let cancelled = AtomicBool::new(true);
        let result = await_recognition(
            &cancelled,
            || op.Status().map(|s| s.0),
            || op.Cancel(),
            || op.GetResults(),
            || std::thread::yield_now(),
        );
        assert!(matches!(result, Err(NativeOcrError::Cancelled)));
        assert_ne!(op.Status().unwrap().0, 0);
    }

    fn render_sample_bgra(text: &str, width: u32, height: u32) -> Vec<u8> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width as i32;
            info.bmiHeader.biHeight = -(height as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB.0;
            let mut bits = std::ptr::null_mut();
            let dib =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old_bmp = SelectObject(dc, HGDIOBJ(dib.0));
            let bg = CreateSolidBrush(COLORREF(0x00ff_ffff));
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            FillRect(dc, &rc, bg);
            let _ = DeleteObject(HGDIOBJ(bg.0));
            let font = CreateFontW(
                44,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                DEFAULT_PITCH.0 as u32,
                w!("Segoe UI"),
            );
            let old_font = SelectObject(dc, HGDIOBJ(font.0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0x0010_1010));
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(
                dc,
                &mut wide,
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let _ = GdiFlush();
            let len = (width * height * 4) as usize;
            let mut out = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
            for px in out.chunks_exact_mut(4) {
                px[3] = 255;
            }
            SelectObject(dc, old_font);
            let _ = DeleteObject(HGDIOBJ(font.0));
            SelectObject(dc, old_bmp);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(dc);
            out
        }
    }

    #[test]
    fn native_ocr_handles_cancellation_invalid_geometry_and_live_text_when_pack_present() {
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            recognize(4, 4, &[255; 64], false, &cancelled),
            Err(NativeOcrError::Cancelled)
        );
        let active = AtomicBool::new(false);
        assert_eq!(
            recognize(0, 4, &[], false, &active),
            Err(NativeOcrError::InvalidGeometry)
        );
        if available_languages().is_empty() {
            return;
        }
        let pixels = render_sample_bgra("OTTER 2026", 420, 120);
        let doc = recognize(420, 120, &pixels, false, &active).unwrap();
        let upper = doc.full_text.to_ascii_uppercase();
        assert!(
            upper.contains("OTTER") && upper.contains("2026"),
            "unexpected WinRT OCR output: {:?}",
            doc.full_text
        );
        assert!(!doc.lines.is_empty());
        assert!(doc.lines[0].left >= 0.0 && doc.lines[0].left + doc.lines[0].width <= 420.5);
    }
}
