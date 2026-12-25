//! Tutorial masks remain source-space edits. A pin receives only its visible crop,
//! with ordinary editor elements on the unmasked base instead of baked-in pixels.
use super::*;
use crate::desktop::{clipboard_editable, open_image::PreparedDocument};
use crate::{
    editor::{effect_rect::RedactionFill, Editor},
    stroke_style::Color,
    viewport::Point,
};
use otter_core::{native_ocr_text::OcrDocument, sop_document::MAX_MASKS};

pub(super) fn visible(step: &SopStep, crop: SopRect) -> impl Iterator<Item = SopRect> + '_ {
    step.masks.iter().filter_map(move |r| {
        let x = r.x.max(crop.x);
        let y = r.y.max(crop.y);
        let right = r.right().min(crop.right());
        let bottom = r.bottom().min(crop.bottom());
        (x < right && y < bottom).then(|| SopRect {
            x: x - crop.x,
            y: y - crop.y,
            width: right - x,
            height: bottom - y,
        })
    })
}

#[derive(Clone)]
pub(in crate::desktop) struct Pin {
    pub image: Image,
    pub masks: Vec<SopRect>,
}
impl Pin {
    pub(in crate::desktop) fn prepare(self) -> Result<PreparedDocument> {
        let mut doc = PreparedDocument::from_image(self.image, true)?;
        doc.edit_on_open = true;
        doc.record_history = false;
        doc.ordinary_capture = false;
        if !self.masks.is_empty() {
            let mut editor = Editor::default();
            let point = |x: u32, y: u32| Point {
                x: x as f32,
                y: y as f32,
            };
            let edits = self
                .masks
                .iter()
                .map(|r| {
                    (
                        point(r.x, r.y),
                        point(r.right(), r.bottom()),
                        RedactionFill::Solid(Color(9, 12, 17)),
                    )
                })
                .collect::<Vec<_>>();
            if !editor
                .redact_rectangles_styled(&edits)
                .map_err(|_| E_FAIL)?
            {
                return Err(E_FAIL.into());
            }
            doc.editable = Some(clipboard_editable::Prepared {
                fresh_text: false,
                editor,
                opacity: 1.,
                frame_style: Default::default(),
            });
        }
        Ok(doc)
    }
}

pub(in crate::desktop) fn detected_masks(
    (w, h): (u32, u32),
    doc: &OcrDocument,
    cancel: &AtomicBool,
) -> Result<Vec<SopRect>> {
    check(cancel)?;
    if (doc.source_width, doc.source_height) != (w, h)
        || (doc.full_text.lines().count() != doc.lines.len()
            && !sensitive_patterns::find_spans(&doc.full_text).is_empty())
    {
        return Err(E_FAIL.into());
    }
    let mut masks = Vec::new();
    for line in &doc.lines {
        check(cancel)?;
        if sensitive_patterns::find_spans(&line.text).is_empty() {
            continue;
        }
        let right = line.left + line.width;
        let bottom = line.top + line.height;
        if ![line.left, line.top, right, bottom]
            .iter()
            .all(|v| v.is_finite())
            || line.width <= 0.
            || line.height <= 0.
        {
            return Err(E_INVALIDARG.into());
        }
        let (x0, y0) = (line.left as u32, line.top as u32);
        let (x1, y1) = ((right.ceil() as u32).min(w), (bottom.ceil() as u32).min(h));
        if x0 >= x1 || y0 >= y1 || masks.len() >= MAX_MASKS {
            return Err(E_FAIL.into());
        }
        let (x, y) = (x0.saturating_sub(2), y0.saturating_sub(2));
        let r = SopRect {
            x,
            y,
            width: x1.saturating_add(2).min(w) - x,
            height: y1.saturating_add(2).min(h) - y,
        };
        if !masks.contains(&r) {
            masks.push(r);
        }
    }
    Ok(masks)
}
