//! Local masking is an editor command, independent of one-shot egress consent.
use super::{
    display_snapshot, extension_document, file_dialog, modal_message, pin_egress_ocr::Proof,
    pin_palette_source::Source, State,
};
use crate::{ui_text::text as tr, viewport::Point};
use windows::{
    core::{Error, Result},
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

#[path = "sensitive_review_scan.rs"]
mod scan;

pub(super) fn capture_masks(
    data: &serde_json::Value,
    size: [u32; 2],
) -> Option<Vec<(Point, Point)>> {
    Some(
        scan::scan(data, size)?
            .into_iter()
            .map(|item| item.area)
            .collect(),
    )
}

pub(super) fn eligible(state: &State) -> bool {
    display_snapshot::static_pin_ready(state)
        && !state.pin_locked.get()
        && !state.session_end.paused()
        && Source::display_available(state)
}

pub(super) unsafe fn auto_redact(hwnd: HWND, state: &State) -> Result<()> {
    if !state.lifetime.owns(hwnd) || !eligible(state) {
        return Ok(());
    }
    extension_document::observe(state);
    let found = {
        let doc = state.extension_document.borrow();
        Proof::local_payload(state, &doc)
            .and_then(|data| areas(state, data))
            .or_else(|| {
                super::local_ocr_job::cached_payload(state).and_then(|data| areas(state, &data))
            })
    };
    if let Some(lines) = found {
        return finish(hwnd, state, lines);
    }
    if super::extension_commands::request_mask(hwnd, state)? {
        return Ok(());
    }
    if super::local_ocr_job::start_mask(hwnd, state) {
        return Ok(());
    }
    notice(hwnd, state, tr("review-ocr-offline"))
}

fn areas(state: &State, data: &serde_json::Value) -> Option<Vec<(Point, Point)>> {
    let c = state.canvas.borrow();
    let im = c.image.as_ref()?;
    let frame = c.editor.annotation_frame();
    // A worker recognizes the composed frame (crop/layer dimensions),
    // whereas a stored base attachment uses the original image dimensions.
    let base = [im.width, im.height];
    let size = frame
        .map(|f| [f.width.round() as u32, f.height.round() as u32])
        .or_else(|| c.editor.layers().map(|l| [l.size.0, l.size.1]))
        .filter(|[w, h]| {
            data["sourceWidth"].as_u64() == Some(*w as u64)
                && data["sourceHeight"].as_u64() == Some(*h as u64)
        })
        .unwrap_or(base);
    let mut lines = scan::scan(data, size)?;
    if let Some(f) = frame {
        for line in &mut lines {
            for p in [&mut line.area.0, &mut line.area.1] {
                p.x = f.x as f32 + p.x * f.width as f32 / size[0] as f32;
                p.y = f.y as f32 + p.y * f.height as f32 / size[1] as f32;
            }
        }
    }
    Some(lines.into_iter().map(|l| l.area).collect())
}

pub(super) unsafe fn received(hwnd: HWND, state: &State, data: &serde_json::Value) -> Result<()> {
    let lines = areas(state, data).ok_or_else(|| Error::from(E_FAIL))?;
    finish(hwnd, state, lines)
}

unsafe fn notice(hwnd: HWND, state: &State, message: &str) -> Result<()> {
    super::extension_notices::show(hwnd, state, None, tr("tool-auto-redact-sensitive"), message)
}

unsafe fn finish(hwnd: HWND, state: &State, lines: Vec<(Point, Point)>) -> Result<()> {
    if !state.lifetime.owns(hwnd) || !eligible(state) {
        return Ok(());
    }
    if lines.is_empty() {
        return notice(hwnd, state, tr("review-no-match"));
    }
    if let Err(e) = commit(state, &lines) {
        notice(hwnd, state, tr("review-mask-unavailable"))?;
        return Err(e);
    }
    super::extension_overlay::sync(hwnd, state)?;
    if state.lifetime.owns(hwnd) {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
        super::pin_settings::refresh(state);
        super::tool_panel::refresh(hwnd);
        notice(
            hwnd,
            state,
            &crate::ui_text::format1("review-auto-masked-count", "count", lines.len() as u32),
        )?;
    }
    Ok(())
}

/// Acknowledgement is single-use. The caller must take a fresh snapshot after
/// this call and revalidate both its own evidence and the policy at publication.
pub(super) unsafe fn confirm(hwnd: HWND, state: &State) -> Result<bool> {
    if !state.force_redaction() {
        return Ok(false);
    }
    run(hwnd, state)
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
        || Proof::text(state)
            .is_some_and(|full| full.lines().any(|line| scan::classify(line).is_some()))
}

pub(super) fn prompt_requires_mask(text: &str) -> bool {
    scan::classify(text).is_some()
}

fn commit(state: &State, choice: &[(Point, Point)]) -> Result<bool> {
    if choice.is_empty() {
        return Ok(false);
    }
    use crate::editor::effect_rect::RedactionFill;
    use crate::stroke_style::Color;
    use otter_core::wave2_prefs::AutoRedactStyle;
    let style = state.interaction_extras.get().redact_style;
    let mut canvas = state.canvas.borrow_mut();
    let styled: Vec<(Point, Point, RedactionFill)> = match style {
        AutoRedactStyle::SolidBlack => choice
            .iter()
            .map(|&(a, b)| (a, b, RedactionFill::Solid(Color(0, 0, 0))))
            .collect(),
        AutoRedactStyle::Mosaic => choice
            .iter()
            .map(|&(a, b)| (a, b, RedactionFill::Mosaic { cell: 12.0 }))
            .collect(),
        AutoRedactStyle::AutoMatchFill => {
            let sample_src = canvas
                .editor
                .layers()
                .map(|l| (l.base.as_ref(), l.size.0, l.size.1))
                .or_else(|| {
                    canvas
                        .image
                        .as_ref()
                        .map(|im| (im.pixels.as_ref(), im.width, im.height))
                });
            choice
                .iter()
                .map(|&(a, b)| {
                    let rgb = sample_src
                        .map(|(px, w, h)| {
                            otter_core::sensitive_patterns::sample_perimeter_rgb(
                                px,
                                w,
                                h,
                                [a.x, a.y, b.x, b.y],
                            )
                        })
                        .unwrap_or([0, 0, 0]);
                    (a, b, RedactionFill::Solid(Color(rgb[0], rgb[1], rgb[2])))
                })
                .collect()
        }
    };
    if !canvas
        .editor
        .redact_rectangles_styled(&styled)
        .map_err(|_| Error::new(E_FAIL, tr("review-mask-unavailable")))?
    {
        return Err(E_ABORT.into());
    }
    Ok(true)
}

unsafe fn run(hwnd: HWND, state: &State) -> Result<bool> {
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
    let reason = tr("review-check-visible");
    // Neither an empty match list nor an unavailable OCR result is an all-clear.
    let question = crate::ui_text::format1("review-manual-check", "reason", reason);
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
