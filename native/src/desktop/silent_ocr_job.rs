//! Zero-pin background OCR job: prefers authorized Loom OCR when online, seamlessly falling back
//! to zero-install offline Windows Runtime OCR (`Windows.Media.Ocr`) when Loom is absent or offline.
use super::{
    capability_job::Source,
    image::Image,
    quick_access_dock::{self as dock, Receipt},
    silent_capture_job::{self, Jobs, Ticket},
    silent_capture_toast::{self, Action, Tone},
    State,
};
use crate::{display_language::DisplayLanguage, loom_extension_session::Target};
use otter_media::native_ocr::NativeOcrError;
use std::{cell::RefCell, sync::atomic::AtomicBool};
use windows::Win32::{
    Foundation::*, System::DataExchange::GetClipboardSequenceNumber, UI::WindowsAndMessaging::*,
};

#[path = "silent_ocr_client.rs"]
mod client;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "silent_ocr_tests.rs"]
mod tests;

pub(super) const TIMER: usize = 0x4F61;

enum OcrOutcome {
    Text(u32, Option<String>),
    Cancelled,
    Offline(String),
    NoLanguagePack,
    Execution(String),
}

thread_local! {
    static JOBS: RefCell<Jobs<OcrOutcome>> = const { RefCell::new(Jobs::new()) };
}

unsafe fn warn(hwnd: HWND, card: Option<u64>, key: &'static str) {
    if let Some(id) = card {
        dock::finish_card(id, Receipt::OcrWarning(key));
        return;
    }
    let _ = silent_capture_toast::show(
        hwnd,
        None,
        Tone::Warning,
        crate::ui_text::text(key),
        "",
        Action::ToPin,
        Some(3200),
    );
}

pub(super) unsafe fn retire(owner: Option<HWND>) {
    if let Some((id, ticket)) = JOBS.with_borrow_mut(|jobs| jobs.retire(owner, TIMER)) {
        dock::cancel_progress(id, ticket);
    }
}

pub(super) fn is_busy() -> bool {
    JOBS.with_borrow(Jobs::is_active)
}

pub(super) unsafe fn start(hwnd: HWND, state: &State, image: Image, origin: POINT) {
    start_with_source(hwnd, state, image, origin, || {
        Source::Discovery(crate::loom_discovery::Config::from_env())
    });
}

pub(super) unsafe fn start_card(hwnd: HWND, state: &State, image: Image, origin: POINT, id: u64) {
    start_with_runner(
        hwnd,
        state,
        image,
        origin,
        Some(id),
        GetClipboardSequenceNumber(),
        || Source::Discovery(crate::loom_discovery::Config::from_env()),
        default_native_ocr,
    );
}

pub(super) unsafe fn start_with_source(
    hwnd: HWND,
    state: &State,
    image: Image,
    origin: POINT,
    make_source: impl FnOnce() -> Source,
) {
    start_with_sequence(
        hwnd,
        state,
        image,
        origin,
        GetClipboardSequenceNumber(),
        make_source,
    );
}

pub(super) fn default_native_ocr(
    image: &Image,
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<Option<String>, NativeOcrError> {
    let (doc, codes) = super::local_ocr_job::offline::scan(
        image.width,
        image.height,
        &image.pixels,
        prefer_zh,
        cancel,
    )?;
    let merged = otter_core::native_ocr_codes::merge_ocr_and_codes_text(&doc.full_text, &codes);
    let trimmed = merged.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
}

unsafe fn start_with_sequence(
    hwnd: HWND,
    state: &State,
    image: Image,
    origin: POINT,
    sequence: u32,
    make_source: impl FnOnce() -> Source,
) {
    start_with_runner(
        hwnd,
        state,
        image,
        origin,
        None,
        sequence,
        make_source,
        default_native_ocr,
    );
}

unsafe fn start_with_runner(
    hwnd: HWND,
    state: &State,
    image: Image,
    origin: POINT,
    card: Option<u64>,
    sequence: u32,
    make_source: impl FnOnce() -> Source,
    run_native: impl FnOnce(&Image, bool, &AtomicBool) -> Result<Option<String>, NativeOcrError>
        + Send
        + 'static,
) {
    let ticket = silent_capture_job::supersede();
    if card.is_none() {
        silent_capture_toast::stage_image(hwnd, image.clone(), origin);
    }
    let catalog = state.extensions.borrow().snapshot.clone();
    let use_loom = catalog.as_ref().is_some_and(|c| client::is_supported(c));
    let loom_target = if use_loom {
        let Some(target) = super::document_state::new_unit_id()
            .ok()
            .and_then(|id| Target::new(id.as_str(), 1).ok())
        else {
            warn(hwnd, card, "toast-ocr-failed");
            return;
        };
        Some((make_source(), catalog.expect("checked"), target))
    } else {
        None
    };
    let prefer_zh = crate::ui_text::current_language() == DisplayLanguage::SimplifiedChinese;
    if card.is_none() {
        let loading = crate::ui_text::text("toast-ocr-loading");
        let _ =
            silent_capture_toast::show(hwnd, None, Tone::Loading, loading, "", Action::None, None);
    }
    if !ticket.current() {
        return;
    }
    let launch = JOBS.with_borrow_mut(|jobs| {
        jobs.start_for_card(hwnd, ticket, TIMER, "otter-silent-ocr", card, move |stop| {
            let map_native = |res: Result<Option<String>, NativeOcrError>| match res {
                Ok(text) => OcrOutcome::Text(sequence, text),
                Err(NativeOcrError::Cancelled) => OcrOutcome::Cancelled,
                Err(NativeOcrError::NoLanguagePack) => OcrOutcome::NoLanguagePack,
                Err(err) => OcrOutcome::Execution(err.to_string()),
            };
            if let Some((source, catalog, target)) = loom_target {
                match client::run_ocr(
                    source,
                    &catalog,
                    &target,
                    &image,
                    &stop.cancel,
                    &stop.interrupt,
                ) {
                    Ok(text) => return Ok(OcrOutcome::Text(sequence, text)),
                    Err(client::Failure::Cancelled) => return Ok(OcrOutcome::Cancelled),
                    Err(client::Failure::Execution(error)) => {
                        return Ok(OcrOutcome::Execution(error));
                    }
                    Err(client::Failure::Offline(error)) => {
                        // Loom disconnected mid-flight: fall back to offline Windows OCR.
                        return Ok(match run_native(&image, prefer_zh, &stop.cancel) {
                            Err(NativeOcrError::NoLanguagePack) => OcrOutcome::Offline(error),
                            other => map_native(other),
                        });
                    }
                }
            }
            Ok(map_native(run_native(&image, prefer_zh, &stop.cancel)))
        })
    });
    if let Err(error) = launch {
        eprintln!("native-silent-ocr: {error}");
        warn(hwnd, card, "toast-ocr-failed");
    } else if let Some(id) = card {
        dock::finish_card(id, Receipt::Recognizing(ticket));
    }
}

pub(super) unsafe fn poll(hwnd: HWND, _state: &State) {
    poll_with_sequence(hwnd, || GetClipboardSequenceNumber());
}

unsafe fn poll_with_sequence(hwnd: HWND, sequence: impl Fn() -> u32) {
    let card = JOBS.with_borrow(Jobs::active_card);
    let Some((ticket, result)) = JOBS.with_borrow_mut(|jobs| jobs.take_result(hwnd, TIMER)) else {
        return;
    };
    match result {
        Ok(OcrOutcome::Text(expected, Some(text))) => {
            publish(hwnd, card, ticket, expected, text, sequence);
        }
        Ok(OcrOutcome::Text(_, None)) => warn(hwnd, card, "toast-ocr-empty"),
        Ok(OcrOutcome::Cancelled) => {
            if let Some(id) = card {
                dock::cancel_progress(id, ticket);
            }
        }
        Ok(OcrOutcome::NoLanguagePack) => {
            warn(hwnd, card, "toast-ocr-no-lang-pack");
        }
        Ok(OcrOutcome::Offline(error)) => {
            eprintln!("native-silent-ocr: {error}");
            warn(hwnd, card, "toast-ocr-offline");
        }
        Ok(OcrOutcome::Execution(error)) | Err(error) => {
            eprintln!("native-silent-ocr: {error}");
            warn(hwnd, card, "toast-ocr-failed");
        }
    }
}

unsafe fn publish(
    hwnd: HWND,
    card: Option<u64>,
    ticket: Ticket,
    expected_sequence: u32,
    text: String,
    sequence: impl Fn() -> u32,
) {
    let valid = || ticket.current() && IsWindow(Some(hwnd)).as_bool();
    let result = super::clipboard::copy_extension_text_guarded(
        hwnd,
        &text,
        || expected_sequence != 0 && sequence() == expected_sequence && valid(),
        valid,
    );
    // Clipboard ownership notification is synchronous and may dispatch messages.
    if !valid() {
        // take_result already detached this worker. A newer operation may now own the same card.
        if let Some(id) = card {
            dock::cancel_progress(id, ticket);
        }
        return;
    }
    if result.is_err() {
        warn(hwnd, card, "toast-ocr-failed");
        return;
    }
    if let Some(id) = card {
        dock::finish_card(id, Receipt::OcrCopied(text.chars().count()));
        return;
    }
    let title = crate::ui_text::format(
        "toast-ocr-copied",
        &[("count", text.chars().count().to_string().into())],
    );
    let _ = silent_capture_toast::show(
        hwnd,
        None,
        Tone::Success,
        title,
        summarize(&text),
        Action::ToPin,
        Some(2000),
    );
}

pub(super) fn summarize(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut summary = String::new();
    for _ in 0..32 {
        let Some(ch) = chars.next() else { break };
        summary.push(match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                '↵'
            }
            '\n' => '↵',
            other => other,
        });
    }
    if chars.peek().is_some() {
        summary.pop();
        summary.push('…');
    }
    summary
}

pub(super) fn shutdown() {
    unsafe { retire(None) };
    for worker in JOBS.with_borrow_mut(Jobs::drain) {
        let _ = worker.join();
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-loom",
        feature = "test-capture"
    )
))]
pub(super) fn test_wait_finished() {
    silent_capture_job::wait_finished(|| JOBS.with_borrow(Jobs::pending));
}
