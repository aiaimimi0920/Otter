//! Edit-strip cached-result actions and catalog/source generation changes; cache keys retain lightweight evidence only, without paint/drag attachment parsing.
use super::{
    extension_document::{self, Stamp},
    extension_visuals, State,
};
use crate::{extension_visual, loom_extension_snapshot::Snapshot};
use std::sync::{Arc, Weak};
use windows::{core::Result, Win32::Foundation::*};
#[derive(Default)]
pub(super) struct Cache {
    catalog: Weak<Snapshot>,
    stamp: Option<Stamp>,
    missing: bool,
    local_ocr: Option<u64>,
    edited_ocr: bool,
    language_redraw: bool,
    pub(super) bake: super::translation_bake_job::Owner,
}
impl Cache {
    fn matches(
        &self,
        catalog: Option<&Arc<Snapshot>>,
        document: &extension_document::Owner,
        local_ocr: Option<u64>,
    ) -> bool {
        let same = match catalog {
            Some(snapshot) => self.catalog.ptr_eq(&Arc::downgrade(snapshot)),
            None => self.missing,
        };
        same && self.local_ocr == local_ocr
            && self.edited_ocr == document.translations.has_local_edits()
            && self.stamp.as_ref().is_some_and(|stamp| {
                if self.edited_ocr {
                    stamp.matches(document)
                } else {
                    stamp.same_attachments(document)
                }
            })
    }
}
pub(super) unsafe fn sync(hwnd: HWND, state: &State) -> Result<bool> {
    extension_document::observe(state);
    let snapshot = state.extensions.borrow().snapshot.clone();
    let local_token = super::local_ocr_job::overlay_token(state);
    let document = state.extension_document.borrow();
    let mut cache = state.extension_overlay.borrow_mut();
    if cache.matches(snapshot.as_ref(), &document, local_token) {
        drop(cache);
        drop(document);
        return refresh_language(hwnd, state);
    }
    let local_visual = local_token.and_then(|_| super::local_ocr_job::visible_visual(state));
    let mut local_inline =
        local_token.and_then(|_| super::local_ocr_job::active_inline_payload(state));
    let mut canvas = state.canvas.borrow_mut();
    cache.bake.revoke();
    canvas.translation_preparing = false;
    let cached = canvas.translation.take();
    // Revoke old projections first; failed preparation must not keep displaying already-revoked/invalid old scenes.
    let captured = extension_visuals::clear(&mut canvas);
    cache.catalog = snapshot.as_ref().map(Arc::downgrade).unwrap_or_default();
    cache.stamp = Some(document.stamp());
    cache.missing = snapshot.is_none();
    cache.local_ocr = local_token;
    cache.edited_ocr = document.translations.has_local_edits();
    cache.language_redraw = false;
    let result = if let Some(revision) = document.revision() {
        crate::surface_viewport::Viewport::from_window(hwnd)
            .and_then(|viewport| {
                let mut visuals =
                    extension_visual::project(snapshot.as_deref(), &document.store, revision);
                // A committed replacement must not be painted over (or copied)
                // by the original OCR Surface. Leave the attachment itself intact.
                if cache.edited_ocr {
                    visuals.retain(|v| v.attachment != "neuro.official/ocr.result");
                }
                if !visuals
                    .iter()
                    .any(|v| v.plugin == extension_visual::OCR && !v.placeholder)
                {
                    if let Some(local) = local_visual {
                        visuals.push(local);
                    }
                } else {
                    local_inline = None;
                }
                let retain_rows = cache.edited_ocr
                    && !visuals.iter().any(|v| {
                        !v.placeholder
                            && matches!(
                                v.plugin.as_str(),
                                extension_visual::OCR | extension_visual::TRANSLATE
                            )
                    });
                let mut views = extension_visuals::Views::prepare(visuals, viewport.logical())?;
                if let Some(layer) = cached.as_ref().filter(|l| {
                    retain_rows
                        && l.blocks.ocr_only
                        && l.current(&canvas, None)
                        && l.blocks.key.source_revision == revision
                        && document.translations.local_key() == Some(&l.blocks.key)
                        && state.resolved_display.borrow().is_none()
                }) {
                    views.retain_ocr_rows(&canvas, layer)?;
                }
                Ok(views)
            })
            .map(|views| {
                let frame = state.resolved_display.borrow();
                let bound = views.bind(&canvas, frame.as_ref());
                if frame.is_none()
                    && canvas.pinned
                    && !canvas.live_pin
                    && state.anim_pin.borrow().is_none()
                {
                    let active = bound.active(&canvas, None, true);
                    match super::translation_layer::Layer::prepare(
                        &canvas, &document, revision, cached, active,
                    ) {
                        Ok(super::translation_layer::Prepared::Ready(layer)) => {
                            canvas.translation = layer
                        }
                        Ok(super::translation_layer::Prepared::Pending(request)) => {
                            // A failed timer must not turn a visible translation
                            // request into permission to export source pixels.
                            canvas.translation_preparing = true;
                            if let Err(error) = cache.bake.submit(hwnd, request) {
                                eprintln!("native-translation-backdrop: {error}");
                            }
                        }
                        Err(error) => eprintln!("native-translation-backdrop: {error}"),
                    }
                    if active && canvas.translation.is_some() {
                        bound.shared().suppress_translation();
                    } else if !active && canvas.translation.is_none() {
                        let saved = document.translations.local_key();
                        if let Some((ref digest, ref payload)) = local_inline
                            .as_ref()
                            .filter(|(digest, _)| saved.is_none_or(|k| &k.ocr_digest == digest))
                        {
                            match super::translation_layer::Layer::prepare_local_ocr(
                                &canvas, &document, revision, None, digest, payload,
                            ) {
                                Ok(super::translation_layer::Prepared::Ready(layer)) => {
                                    canvas.translation = layer;
                                }
                                Ok(super::translation_layer::Prepared::Pending(_)) => {}
                                Err(error) => eprintln!("native-local-ocr-inline: {error}"),
                            }
                        } else if saved.is_some() {
                            match super::local_ocr_inline::saved_layer(
                                &canvas,
                                &document.translations,
                            ) {
                                Ok(layer) => canvas.translation = layer,
                                Err(error) => {
                                    canvas.translation_preparing = true;
                                    eprintln!("native-local-ocr-inline: {error}");
                                }
                            }
                        }
                    }
                }
                canvas.extension_views = Some(bound);
            })
    } else {
        Ok(())
    };
    drop(canvas);
    drop(document);
    drop(cache);
    super::translation_gesture::cancel(hwnd, state, true);
    if captured && windows::Win32::UI::Input::KeyboardAndMouse::GetCapture() == hwnd {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
    }
    super::translation_hud::refresh(hwnd, state);
    super::hit_region::update(hwnd, state)?;
    extension_visuals::invalidate(hwnd);
    super::pin_window::stationary::refresh(hwnd, state)?;
    result.map(|_| true)
}
pub(super) unsafe fn refresh_language(hwnd: HWND, state: &State) -> Result<bool> {
    let views = {
        let snapshot = state.extensions.borrow();
        let document = state.extension_document.borrow();
        let local_token = super::local_ocr_job::overlay_token(state);
        if !state.extension_overlay.borrow().matches(
            snapshot.snapshot.as_ref(),
            &document,
            local_token,
        ) {
            return Ok(false);
        }
        let canvas = state.canvas.borrow();
        canvas
            .extension_views
            .as_ref()
            .and_then(|bound| bound.views(&canvas, state.resolved_display.borrow().as_ref()))
    };
    let Some(views) = views else {
        return Ok(false);
    };
    let changed = views.refresh_language(crate::ui_text::current_language())?;
    redraw_language(&state.extension_overlay, changed, || {
        extension_visuals::invalidate(hwnd);
        super::pin_window::stationary::refresh(hwnd, state)
    })
}
fn redraw_language(
    cache: &std::cell::RefCell<Cache>,
    changed: bool,
    repaint: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    {
        let mut cache = cache.borrow_mut();
        cache.language_redraw |= changed;
        if !cache.language_redraw {
            return Ok(false);
        }
    }
    // Release all owner borrows before synchronous window calls. A failed repaint retries at normal settlement.
    repaint()?;
    cache.borrow_mut().language_redraw = false;
    Ok(true)
}
pub(super) fn current(state: &State) -> bool {
    let local_token = super::local_ocr_job::overlay_token(state);
    let cache = state.extension_overlay.borrow();
    let remote = cache.catalog.upgrade().is_some_and(|catalog| {
        state
            .extensions
            .borrow()
            .snapshot
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, &catalog))
    });
    let local = cache.missing
        && state.extensions.borrow().snapshot.is_none()
        && (local_token.is_some()
            || state
                .extension_document
                .borrow()
                .translations
                .local_key()
                .is_some());
    (remote || local)
        && cache.local_ocr == local_token
        && cache.stamp.as_ref().is_some_and(|s| {
            let document = state.extension_document.borrow();
            if cache.edited_ocr || document.translations.has_local_edits() {
                s.matches(&document)
            } else {
                s.same_attachments(&document)
            }
        })
}
pub(super) fn available(state: &State, translation: bool) -> bool {
    super::extension_commands::available(state, translation)
}
pub(super) unsafe fn toggle(hwnd: HWND, state: &State, translation: bool) -> Result<()> {
    super::extension_commands::request(hwnd, state, translation)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "extension_overlay_redraw_tests.rs"]
mod redraw_tests;
