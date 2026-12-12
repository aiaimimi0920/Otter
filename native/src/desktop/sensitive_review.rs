//! Explicitly review cached OCR. This module never executes a command, acquires
//! new pixels, reads the clipboard or sends data. Applying masks stops egress.
use super::{
    display_snapshot, extension_document, file_dialog, modal_message, pin_egress_ocr::Proof,
    pin_palette_source::Source, State,
};
use crate::{ui_text::text as tr, viewport::Point};
use windows::{
    core::{Error, Result},
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

#[path = "sensitive_review_panel.rs"]
mod panel;
#[path = "sensitive_review_scan.rs"]
mod scan;

pub(super) fn eligible(state: &State) -> bool {
    display_snapshot::static_pin_ready(state)
        && !state.pin_locked.get()
        && !state.session_end.paused()
        && Source::display_available(state)
}

pub(super) unsafe fn review(hwnd: HWND, state: &State) -> Result<()> {
    run(hwnd, state, false).map(|_| ())
}

/// Acknowledgement is single-use. The caller must take a fresh snapshot after
/// this call and revalidate both its own evidence and the policy at publication.
pub(super) unsafe fn confirm(hwnd: HWND, state: &State) -> Result<bool> {
    if !state.force_redaction() {
        return Ok(false);
    }
    run(hwnd, state, true)
}

fn candidates(state: &State) -> Option<Vec<scan::Candidate>> {
    let doc = state.extension_document.borrow();
    let data = Proof::fresh_payload(state, &doc)?;
    let canvas = state.canvas.borrow();
    let image = canvas.image.as_ref()?;
    scan::scan(data, [image.width, image.height])
}

/// Image tasks may not edit a read-only reference. Reject matches and direct
/// the owner to the separate masking workflow before a new review.
pub(super) fn image_requires_mask(state: &State) -> bool {
    candidates(state).is_some_and(|lines| !lines.is_empty())
}

pub(super) fn prompt_requires_mask(text: &str) -> bool {
    scan::classify(text).is_some()
}

fn commit(state: &State, choice: &[(Point, Point)]) -> Result<bool> {
    if choice.is_empty() {
        return Ok(false);
    }
    let mut canvas = state.canvas.borrow_mut();
    if !canvas
        .editor
        .redact_rectangles(choice)
        .map_err(|_| Error::new(E_FAIL, tr("review-mask-unavailable")))?
    {
        return Err(E_ABORT.into());
    }
    Ok(true)
}

unsafe fn run(hwnd: HWND, state: &State, sharing: bool) -> Result<bool> {
    if !state.lifetime.owns(hwnd) || !eligible(state) || IsIconic(hwnd).as_bool() {
        return Ok(false);
    }
    extension_document::observe(state);
    let required = state.force_redaction();
    let stamp = state.extension_document.borrow().stamp();
    let (image, display) = {
        let c = state.canvas.borrow();
        (
            c.image.clone().ok_or_else(|| Error::from(E_FAIL))?,
            display_snapshot::Stamp::geometry(&c),
        )
    };
    let base = image.pixels.downgrade();
    let current = || {
        if !state.lifetime.owns(hwnd)
            || IsIconic(hwnd).as_bool()
            || state.force_redaction() != required
            || state.pin_locked.get()
            || state.group_locked.get()
            || state.is_art()
            || state.session_end.paused()
            || !Source::display_available(state)
            || !display_snapshot::ready(state)
            || !stamp.matches(&state.extension_document.borrow())
        {
            return false;
        }
        let canvas = state.canvas.borrow();
        display.matches(&canvas, None)
            && canvas
                .image
                .as_ref()
                .is_some_and(|im| base.ptr_eq(&im.pixels.downgrade()))
    };
    let Some(_dialog) = file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(false);
    };
    let candidates = candidates(state);
    if let Some(lines) = candidates.as_ref().filter(|v| !v.is_empty()) {
        let choice = panel::choose(hwnd, &image, lines, required, &current)?;
        if !current() || !commit(state, &choice)? {
            return Ok(false);
        }
        // The redaction changes recognition provenance: immediately retire
        // the old text overlays before the user inspects the new result.
        super::extension_overlay::sync(hwnd, state)?;
        if state.lifetime.owns(hwnd) {
            super::extension_notices::show(
                hwnd,
                state,
                None,
                tr("ai-sensitive-review"),
                tr("review-mask-done"),
            )?;
        }
        return Ok(false);
    }
    let reason = tr(if candidates.is_some() {
        "review-no-match"
    } else {
        "review-no-ocr"
    });
    if !sharing {
        modal_message::show(
            Some(hwnd),
            reason,
            tr("ai-sensitive-review"),
            MB_OK | MB_ICONWARNING,
        );
        return Ok(false);
    }
    // Neither an empty match list nor an unavailable OCR result is an all-clear.
    let question = crate::ui_text::format("review-manual-check", &[("reason", reason.into())]);
    let answer = modal_message::show(
        Some(hwnd),
        question,
        tr("ai-sensitive-review"),
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    );
    Ok(answer == IDYES && current())
}

#[cfg(test)]
#[path = "sensitive_review_tests.rs"]
mod tests;
