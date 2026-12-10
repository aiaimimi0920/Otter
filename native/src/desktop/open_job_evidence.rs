//! Image-open publication evidence. Derived palette cards also bind to the exact display version.
use crate::{
    desktop::{canvas::Canvas, open_image::PreparedDocument, pin_palette_card::Origin, State},
    editor::DocumentStamp,
    pixels::Pixels,
};

pub(super) enum DocumentToken {
    Document(DocumentStamp, Option<Pixels>),
    Palette(Box<Origin>),
}

impl DocumentToken {
    pub(super) fn capture(canvas: &Canvas) -> Self {
        Self::Document(
            canvas.editor.document_stamp(),
            canvas.image.as_ref().map(|image| image.pixels.clone()),
        )
    }

    pub(super) fn attach_to_pin(self, state: &State, pins: &mut [PreparedDocument]) -> bool {
        let Self::Palette(origin) = self else {
            return true;
        };
        if !origin.current(state) {
            return false;
        }
        let [pin] = pins else { return false };
        pin.palette_origin = Some(origin);
        true
    }

    pub(super) fn matches(&self, canvas: &Canvas) -> bool {
        let Self::Document(stamp, pixels) = self else {
            return false;
        };
        stamp.matches(&canvas.editor)
            && canvas.minified.is_none()
            && canvas.editor.draft().is_none()
            && canvas.selection_drag.is_none()
            && canvas.marquee.is_none()
            && canvas.path_drag.is_none()
            && canvas.erase_gesture.is_none()
            && match (pixels, &canvas.image) {
                (None, None) => true,
                (Some(pixels), Some(image)) => pixels.same_storage(&image.pixels),
                _ => false,
            }
    }
}
