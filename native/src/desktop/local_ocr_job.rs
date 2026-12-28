//! Standalone pin-level offline OCR worker (`Windows.Media.Ocr`): provides in-place interactive
//! selectable text overlays (matching Loom OCR), `Ctrl+4` full-text copy, geometry-only line-box
//! caching across sequential `Alt`-drag redactions, and offline sensitive auto-redaction.
use super::{
    clipboard, display_snapshot,
    edit_mode::redaction_snap::SnapGeometry,
    pin_palette_source::{Evidence, Source},
    sensitive_review,
    silent_capture_job::{Jobs, Ticket},
    silent_capture_toast::{self, Action, Tone},
    State,
};
use crate::{
    display_language::DisplayLanguage,
    editor::{DocumentStamp, Editor},
    extension_visual::{self, Visual},
};
use otter_core::native_ocr_text::OcrDocument;
use otter_media::native_ocr::{recognize, NativeOcrError};
use serde_json::Value;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering},
};
use windows::Win32::{Foundation::*, System::DataExchange::GetClipboardSequenceNumber};

pub(super) const TIMER: usize = 0x4F6B;
static NEXT_GEN: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    NEXT_GEN.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone)]
struct TextCache {
    evidence: Evidence,
    payload: Value,
    digest: String,
    scene: Value,
    visible: bool,
    generation: u64,
}

#[derive(Clone)]
pub(super) struct Cached {
    stamp: DocumentStamp,
    text: Option<TextCache>,
    snap: Option<SnapGeometry>,
}

#[derive(Clone, Copy)]
enum Mode {
    Overlay,
    Copy { expected_sequence: u32 },
    Mask,
    Warm,
}

struct PinOutcome {
    mode: Mode,
    stamp: DocumentStamp,
    evidence: Evidence,
    result: Result<
        (
            OcrDocument,
            Value,
            Vec<otter_core::native_ocr_codes::DecodedCode>,
        ),
        NativeOcrError,
    >,
}

#[path = "local_ocr_offline.rs"]
pub(super) mod offline;
use offline::{combined_payload, run_unified_offline};

thread_local! {
    static JOBS: RefCell<Jobs<PinOutcome>> = const { RefCell::new(Jobs::new()) };
}

pub(super) fn cached_payload(state: &State) -> Option<Value> {
    let canvas = state.canvas.borrow();
    cached_payload_for(state, &canvas.editor)
}

pub(super) fn cached_payload_for(state: &State, editor: &Editor) -> Option<Value> {
    let cache = state.local_ocr.borrow();
    let entry = cache.as_ref()?;
    entry
        .stamp
        .matches_recognition_source(editor)
        .then(|| {
            entry
                .text
                .as_ref()
                .filter(|t| t.evidence.current(state))
                .map(|t| t.payload.clone())
        })
        .flatten()
}

/// Geometry-only text line boxes for `Alt`-drag snapping. Valid across sequential Mosaic/Blur/
/// Solid-Redact strokes while base-image spatial geometry (document/crop/mirror/raster) is unchanged.
pub(super) fn cached_snap_geometry(state: &State, editor: &Editor) -> Option<SnapGeometry> {
    let cache = state.local_ocr.borrow();
    let entry = cache.as_ref()?;
    entry
        .stamp
        .matches_snap_geometry(editor)
        .then(|| entry.snap.clone())
        .flatten()
}

/// Retain geometry-only boxes (never OCR text) from a remote Loom OCR attachment so sequential
/// `Alt`-drag redactions also keep snapping after the first privacy mask invalidates the text layer.
pub(super) fn remember_snap_geometry(state: &State, editor: &Editor, snap: SnapGeometry) {
    let mut cache = state.local_ocr.borrow_mut();
    if let Some(entry) = cache.as_mut() {
        if entry.stamp.matches_snap_geometry(editor) {
            entry.snap = Some(snap);
            return;
        }
    }
    *cache = Some(Cached {
        stamp: editor.document_stamp(),
        text: None,
        snap: Some(snap),
    });
}

/// Monotonic token representing the currently visible standalone OCR overlay (if any and still valid).
pub(super) fn overlay_token(state: &State) -> Option<u64> {
    let canvas = state.canvas.borrow();
    let cache = state.local_ocr.borrow();
    let entry = cache.as_ref()?;
    if !entry.stamp.matches_recognition_source(&canvas.editor) {
        return None;
    }
    let text = entry.text.as_ref().filter(|t| t.visible)?;
    // Keep this exact generation mounted through message settlement and Enter/blur.
    // Reusing OCR for copy, masking or a new overlay still requires full readiness.
    let editing = canvas.translation.as_ref().is_some_and(|l| {
        l.editing.is_some()
            && l.blocks.ocr_only
            && l.blocks.key.ocr_digest == text.digest
            && l.current(&canvas, None)
    });
    let current = if editing {
        text.evidence.matches_overlay_source(state)
    } else {
        text.evidence.current(state)
    };
    current.then_some(text.generation)
}

/// Return `(sha256_digest, payload)` when the standalone offline OCR overlay is visible & valid.
pub(super) fn active_inline_payload(state: &State) -> Option<(String, Value)> {
    let canvas = state.canvas.borrow();
    let cache = state.local_ocr.borrow();
    let entry = cache.as_ref()?;
    if !entry.stamp.matches_recognition_source(&canvas.editor) {
        return None;
    }
    let text = entry
        .text
        .as_ref()
        .filter(|t| t.visible && t.evidence.current(state))?;
    Some((text.digest.clone(), text.payload.clone()))
}

/// Build the sanitized declarative Surface `Visual` for the active offline OCR overlay.
pub(super) fn visible_visual(state: &State) -> Option<Visual> {
    let canvas = state.canvas.borrow();
    let cache = state.local_ocr.borrow();
    let entry = cache.as_ref()?;
    if !entry.stamp.matches_recognition_source(&canvas.editor) {
        return None;
    }
    let text = entry
        .text
        .as_ref()
        .filter(|t| t.visible && t.evidence.current(state))?;
    extension_visual::local_ocr(&text.scene, text.generation)
}

pub(super) unsafe fn retire(owner: Option<HWND>) {
    JOBS.with_borrow_mut(|jobs| jobs.retire(owner, TIMER));
}

pub(super) fn shutdown() {
    unsafe { retire(None) };
    for worker in JOBS.with_borrow_mut(Jobs::drain) {
        let _ = worker.join();
    }
}

#[cfg(test)]
pub(super) fn busy() -> bool {
    JOBS.with_borrow(Jobs::is_active)
}

/// Static pin `[T]` action: toggles cached in-place OCR text overlay
/// immediately, or runs offline `Windows.Media.Ocr` and renders selectable text boxes over the pin.
pub(super) unsafe fn toggle_overlay(hwnd: HWND, state: &State) -> bool {
    if !state.lifetime.owns(hwnd)
        || state.modals.blocked()
        || !display_snapshot::static_pin_ready(state)
        || state.session_end.paused()
    {
        return false;
    }
    let toggled = {
        let canvas = state.canvas.borrow();
        let mut cache = state.local_ocr.borrow_mut();
        if let Some(entry) = cache.as_mut() {
            if entry.stamp.matches_recognition_source(&canvas.editor) {
                if let Some(text) = entry.text.as_mut().filter(|t| t.evidence.current(state)) {
                    text.visible = !text.visible;
                    text.generation = next_generation();
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        }
    };
    if toggled {
        if let Err(error) = super::extension_overlay::sync(hwnd, state) {
            eprintln!("native-local-ocr-overlay: {error}");
        }
        super::tool_panel::refresh(hwnd);
        return true;
    }
    let Some((source, evidence)) = Source::capture_document(state) else {
        return false;
    };
    let stamp = state.canvas.borrow().editor.document_stamp();
    launch(hwnd, source, stamp, evidence, Mode::Overlay)
}

pub(super) unsafe fn start_copy(hwnd: HWND, state: &State) -> bool {
    if !state.lifetime.owns(hwnd)
        || state.modals.blocked()
        || !display_snapshot::static_pin_ready(state)
        || state.session_end.paused()
    {
        return false;
    }
    let Some((source, evidence)) = Source::capture_document(state) else {
        return false;
    };
    let stamp = state.canvas.borrow().editor.document_stamp();
    let seq = GetClipboardSequenceNumber();
    launch(
        hwnd,
        source,
        stamp,
        evidence,
        Mode::Copy {
            expected_sequence: seq,
        },
    )
}

pub(super) unsafe fn start_mask(hwnd: HWND, state: &State) -> bool {
    if !state.lifetime.owns(hwnd) || !sensitive_review::eligible(state) {
        return false;
    }
    let Some((source, evidence)) = Source::capture_document(state) else {
        return false;
    };
    let stamp = state.canvas.borrow().editor.document_stamp();
    launch(hwnd, source, stamp, evidence, Mode::Mask)
}

/// Silently populate geometry-only OCR line-box cache in the background when a redaction tool is
/// selected on an unindexed static pin, enabling immediate `Alt`-drag text line snapping.
pub(super) unsafe fn warm_cache(hwnd: HWND, state: &State) {
    if !state.lifetime.owns(hwnd)
        || state.modals.blocked()
        || !display_snapshot::static_pin_ready(state)
        || state.session_end.paused()
    {
        return;
    }
    {
        let canvas = state.canvas.borrow();
        if cached_snap_geometry(state, &canvas.editor).is_some() {
            return;
        }
        if let Some(snap) = super::edit_mode::redaction_snap::store_geometry(
            &state.extension_document.borrow().store,
        ) {
            remember_snap_geometry(state, &canvas.editor, snap);
            return;
        }
    }
    let Some((source, evidence)) = Source::capture_document(state) else {
        return;
    };
    let stamp = state.canvas.borrow().editor.document_stamp();
    let _ = launch(hwnd, source, stamp, evidence, Mode::Warm);
}

unsafe fn launch(
    hwnd: HWND,
    source: Source,
    stamp: DocumentStamp,
    evidence: Evidence,
    mode: Mode,
) -> bool {
    let ticket = Ticket::get();
    let prefer_zh = crate::ui_text::current_language() == DisplayLanguage::SimplifiedChinese;
    let started = JOBS.with_borrow_mut(|jobs| {
        if !matches!(mode, Mode::Warm) {
            jobs.retire(None, TIMER);
        }
        jobs.start(hwnd, ticket, TIMER, "otter-local-ocr", move |stop| {
            let result = match source.compose(&stop.cancel) {
                Ok(image) if matches!(mode, Mode::Warm) => recognize(
                    image.width,
                    image.height,
                    &image.pixels,
                    prefer_zh,
                    &stop.cancel,
                )
                .map(|doc| (doc, Value::Null, Vec::new())),
                Ok(image) => run_unified_offline(
                    image.width,
                    image.height,
                    &image.pixels,
                    prefer_zh,
                    &stop.cancel,
                ),
                Err(_) if stop.cancel.load(Ordering::Acquire) => Err(NativeOcrError::Cancelled),
                Err(error) => Err(NativeOcrError::Engine(error.to_string())),
            };
            Ok(PinOutcome {
                mode,
                stamp,
                evidence,
                result,
            })
        })
    });
    if let Err(error) = started {
        eprintln!("native-local-ocr: {error}");
        return false;
    }
    if matches!(mode, Mode::Overlay | Mode::Copy { .. }) {
        let loading = crate::ui_text::text("toast-ocr-loading");
        let _ = silent_capture_toast::show(
            hwnd,
            None,
            Tone::Loading,
            loading,
            "",
            Action::None,
            Some(15000),
        );
    }
    true
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    let Some((_ticket, result)) = JOBS.with_borrow_mut(|jobs| jobs.take_result(hwnd, TIMER)) else {
        return;
    };
    let Ok(outcome) = result else {
        return;
    };
    if !state.lifetime.owns(hwnd) {
        return;
    }
    let (text_current, snap_current) = {
        let canvas = state.canvas.borrow();
        (
            outcome.stamp.matches_recognition_source(&canvas.editor)
                && outcome.evidence.current(state),
            outcome.stamp.matches_snap_geometry(&canvas.editor),
        )
    };
    if !snap_current || (!text_current && !matches!(outcome.mode, Mode::Warm)) {
        if matches!(outcome.mode, Mode::Overlay | Mode::Copy { .. }) {
            let _ = silent_capture_toast::hide_and_clear(false);
        }
        return;
    }
    match outcome.result {
        Err(NativeOcrError::Cancelled) => {}
        Err(NativeOcrError::NoLanguagePack) => {
            show_warning(
                hwnd,
                state,
                outcome.mode,
                crate::ui_text::text("toast-ocr-no-lang-pack"),
            );
        }
        Err(error) => {
            eprintln!("native-local-ocr: {error}");
            show_warning(
                hwnd,
                state,
                outcome.mode,
                crate::ui_text::text("toast-ocr-failed"),
            );
        }
        Ok((mut doc, scene, codes)) => {
            let snap = SnapGeometry::from_document(&doc);
            if matches!(outcome.mode, Mode::Warm) {
                if let Some(snap) = snap {
                    remember_snap_geometry(state, &state.canvas.borrow().editor, snap);
                }
                return;
            }
            let payload = combined_payload(&mut doc, &codes);
            let has_text =
                !doc.full_text.trim().is_empty() && (snap.is_some() || !codes.is_empty());
            let prev_visible = state
                .local_ocr
                .borrow()
                .as_ref()
                .and_then(|c| c.text.as_ref())
                .is_some_and(|t| t.visible);
            let visible = match outcome.mode {
                Mode::Overlay => has_text,
                Mode::Copy { .. } | Mode::Mask | Mode::Warm => prev_visible && text_current,
            };
            let digest = super::local_ocr_inline::payload_digest(&payload).unwrap_or_default();
            let text_cache = Some(TextCache {
                evidence: outcome.evidence.clone(),
                payload: payload.clone(),
                digest,
                scene,
                visible,
                generation: next_generation(),
            });
            *state.local_ocr.borrow_mut() = Some(Cached {
                stamp: outcome.stamp,
                text: text_cache,
                snap,
            });
            if let Some(key) = state.history_key.borrow().as_ref() {
                state
                    .capture_history
                    .borrow_mut()
                    .apply_ocr(key, doc.full_text.clone());
            }
            match outcome.mode {
                Mode::Warm => {}
                Mode::Overlay => {
                    if !has_text {
                        let _ = silent_capture_toast::show(
                            hwnd,
                            None,
                            Tone::Warning,
                            crate::ui_text::text("toast-ocr-empty"),
                            "",
                            Action::None,
                            Some(2400),
                        );
                    } else {
                        let _ = silent_capture_toast::hide_and_clear(false);
                        if let Err(error) = super::extension_overlay::sync(hwnd, state) {
                            eprintln!("native-local-ocr-overlay: {error}");
                        }
                    }
                    super::tool_panel::refresh(hwnd);
                }
                Mode::Mask => {
                    if sensitive_review::eligible(state) && outcome.evidence.current(state) {
                        if let Err(error) = sensitive_review::received(hwnd, state, &payload) {
                            eprintln!("native-local-ocr-mask: {error}");
                            show_warning(
                                hwnd,
                                state,
                                outcome.mode,
                                crate::ui_text::text("toast-ocr-failed"),
                            );
                        }
                    }
                }
                Mode::Copy { expected_sequence } => {
                    deliver_copy_result(
                        hwnd,
                        state,
                        &outcome.evidence,
                        &doc.full_text,
                        expected_sequence,
                    );
                }
            }
        }
    }
}

#[path = "local_ocr_feedback.rs"]
mod feedback;
use feedback::{deliver_copy_result, show_warning};

#[cfg(test)]
#[path = "local_ocr_codes_tests.rs"]
mod tests;
