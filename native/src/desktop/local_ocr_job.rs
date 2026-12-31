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
use crate::win_prelude::foundation::*;
use crate::{
    display_language::DisplayLanguage,
    editor::{DocumentStamp, Editor},
    extension_visual::{self, Visual},
};
use otter_core::native_ocr_text::OcrDocument;
use otter_media::native_ocr::NativeOcrError;
use serde_json::Value;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering},
};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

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
    codes: Vec<otter_core::native_ocr_codes::DecodedCode>,
    source_size: [u32; 2],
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
    Idle,
    Copy { expected_sequence: u32 },
    Mask,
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
#[path = "local_ocr_cache.rs"]
mod cache;
#[cfg(test)]
pub(super) use cache::seed_for_test;
pub(super) use cache::{cached_full_text, copy_generation};

thread_local! {
    static JOBS: RefCell<Jobs<PinOutcome>> = const { RefCell::new(Jobs::independent()) };
    static IDLE: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
    static RETRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn cached_payload(state: &State) -> Option<Value> {
    let canvas = state.canvas.borrow();
    cached_payload_for(state, &canvas.editor)
}

pub(super) fn cached_payload_for(state: &State, editor: &Editor) -> Option<Value> {
    cache::current(state, editor).and_then(|text| text.full_text().map(|_| text.payload.clone()))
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

/// The optional local-only layout shares the same proof as the editable rows.
pub(super) fn active_inline_payload(
    state: &State,
) -> Option<(String, Value, Option<std::sync::Arc<Value>>)> {
    let text = cache::current(state, &state.canvas.borrow().editor).filter(|t| t.visible)?;
    text.full_text()?;
    let formulas = text.scene["children"]
        .as_array()
        .filter(|nodes| {
            nodes
                .iter()
                .any(|node| node["id"].as_str().is_some_and(|id| id.contains("-local-")))
        })
        .map(|_| std::sync::Arc::new(text.scene.clone()));
    Some((text.digest.clone(), text.payload.clone(), formulas))
}

/// Build the sanitized declarative Surface `Visual` for the active offline OCR overlay.
pub(super) fn visible_visual(state: &State) -> Option<Visual> {
    let text = cache::current(state, &state.canvas.borrow().editor).filter(|t| t.visible)?;
    extension_visual::local_ocr(&text.scene, text.generation)
}

pub(super) unsafe fn retire(owner: Option<HWND>) {
    if owner.is_none() || IDLE.get() == owner {
        IDLE.set(None);
    }
    JOBS.with_borrow_mut(|jobs| jobs.retire(owner, TIMER));
}

pub(super) fn shutdown() {
    unsafe { retire(None) };
    for worker in JOBS.with_borrow_mut(Jobs::drain) {
        let _ = worker.join();
    }
}

pub(super) fn busy() -> bool {
    JOBS.with_borrow(Jobs::is_active)
}

pub(super) fn indexing() -> Option<HWND> {
    IDLE.get()
}

pub(super) fn idle_interrupted() -> bool {
    RETRY.replace(false)
}
pub(super) fn has_cache(state: &State) -> bool {
    state
        .local_ocr
        .borrow()
        .as_ref()
        .is_some_and(|v| v.text.is_some())
}
pub(super) fn current(state: &State) -> bool {
    cache::current(state, &state.canvas.borrow().editor).is_some()
}
pub(super) unsafe fn evict(hwnd: HWND, state: &State) {
    if let Some(cache) = state.local_ocr.borrow_mut().as_mut() {
        cache.text = None;
    }
    if let Err(err) = super::extension_overlay::sync(hwnd, state) {
        eprintln!("native-ocr-evict: {err}");
    }
}
pub(super) fn code_at(state: &State, p: [f32; 2]) -> Option<(u64, String)> {
    let c = state.canvas.borrow();
    let text = cache::current(state, &c.editor)?;
    let [w, h] = text.source_size;
    let [x, y] = c.editor.annotation_frame().map_or(p, |f| {
        [
            (p[0] - f.x as f32) * w as f32 / f.width as f32,
            (p[1] - f.y as f32) * h as f32 / f.height as f32,
        ]
    });
    text.codes.iter().find_map(|code| {
        let [a, b, r, d] = code.bounds?;
        (x >= a && y >= b && x <= a + r && y <= b + d).then(|| (text.generation, code.text.clone()))
    })
}

pub(super) unsafe fn start_idle(hwnd: HWND, state: &State) -> bool {
    if busy() || !state.lifetime.owns(hwnd) || !display_snapshot::static_pin_ready(state) {
        return false;
    }
    let Some((source, evidence)) = Source::capture_document(state) else {
        return false;
    };
    let stamp = state.canvas.borrow().editor.document_stamp();
    launch(hwnd, source, stamp, evidence, Mode::Idle)
}

pub(super) unsafe fn start_copy(hwnd: HWND, state: &State) -> bool {
    if !state.lifetime.owns(hwnd)
        || state.modals.blocked()
        || !display_snapshot::static_pin_ready(state)
        || state.session_end.paused()
    {
        return false;
    }
    let cached = cache::current(state, &state.canvas.borrow().editor)
        .and_then(|t| Some((t.full_text()?.to_owned(), t.evidence.clone())));
    if let Some((text, evidence)) = cached {
        deliver_copy_result(hwnd, state, &evidence, &text, GetClipboardSequenceNumber());
        return true;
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

/// Reuse existing geometry immediately; only the idle driver starts speculative recognition.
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
        }
    }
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
        if !matches!(mode, Mode::Idle) {
            IDLE.set(None);
            jobs.retire(None, TIMER);
        } else {
            RETRY.set(false);
        }
        jobs.start(hwnd, ticket, TIMER, "otter-local-ocr", move |stop| {
            if matches!(mode, Mode::Idle) {
                use windows::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                };
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let result = match source.compose(&stop.cancel) {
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
    if matches!(mode, Mode::Idle) {
        IDLE.set(Some(hwnd));
    }
    if matches!(mode, Mode::Copy { .. }) {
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
    IDLE.set(None);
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
    if !snap_current
        || !text_current
        || (matches!(outcome.mode, Mode::Idle)
            && (state.group_hidden.get()
                || state.shake.hidden.get()
                || !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
                || state.drag.is_busy()
                || state.canvas.borrow().drag.is_some()
                || !outcome.stamp.matches(&state.canvas.borrow().editor)))
    {
        RETRY.set(matches!(outcome.mode, Mode::Idle));
        if matches!(outcome.mode, Mode::Copy { .. }) {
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
            let payload = combined_payload(&mut doc, &codes);
            let update = cache::install(
                state,
                outcome.stamp,
                &outcome.evidence,
                &payload,
                scene,
                snap,
                codes,
                [doc.source_width, doc.source_height],
            );
            if let Some(key) = state
                .history_key
                .borrow()
                .as_ref()
                .filter(|_| !matches!(outcome.mode, Mode::Idle))
            {
                state
                    .capture_history
                    .borrow_mut()
                    .apply_ocr(key, doc.full_text.clone());
            }
            match outcome.mode {
                Mode::Idle => {}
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
            if state.lifetime.owns(hwnd) {
                if update.sync_overlay {
                    if let Err(error) = super::extension_overlay::sync(hwnd, state) {
                        eprintln!("native-local-ocr-overlay: {error}");
                    }
                }
                super::tool_panel::refresh(hwnd);
            }
        }
    }
}

#[path = "local_ocr_feedback.rs"]
mod feedback;
pub(super) use feedback::copy_guarded;
use feedback::{deliver_copy_result, show_warning};

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "local_ocr_input_tests.rs"]
mod input_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "local_ocr_reflow_tests.rs"]
mod reflow_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "local_ocr_codes_tests.rs"]
mod tests;
