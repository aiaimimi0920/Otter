//! Current-display snapshots/freshness evidence for copy/export; snapshots share pixels while evidence retains no images.
use super::{canvas::Canvas, display_frame::Frame, image::Image};
use crate::editor::{DocumentStamp, Editor};
use std::sync::Arc;

/// Publishing only the last committed editor while a redaction is being
/// previewed could disclose exactly the pixels the user intended to remove.
pub(super) fn settled(c: &Canvas) -> bool {
    !c.display_waiting && !c.translation_preparing && locally_settled(c)
}

// Graph inputs refer to a local base/editor, not the producer's own resolved
// display. Including derived graph state here would make readiness order-dependent.
pub(super) fn locally_settled(c: &Canvas) -> bool {
    !c.blocks_wheel()
        && c.callout_drag.is_none()
        && c.text_box_drag.is_none()
        && c.erase_pending.is_none()
        && c.inpaint_draft.is_none()
        && !c.erase_display.as_ref().is_some_and(|r| {
            r.revision == c.editor.revision()
                && c.editor.layers().is_some_and(|l| l.same_storage(&r.source))
        })
        && c.scale_pending.is_none()
        && c.crop_pending.is_none()
        && c.group_translation.is_none()
        && c.group_preview.is_empty()
        && c.selection_effect_preview.is_none()
        && c.inline_text_hidden.is_none()
}

pub(super) fn ready(s: &super::State) -> bool {
    let c = s.canvas.borrow();
    s.inline_text.borrow().is_none()
        && settled(&c)
        && c.translation.as_ref().is_none_or(|t| t.editing.is_none())
}

/// Shared local-pin admission; each output decides which views it can composite.
pub(super) fn static_pin(s: &super::State) -> bool {
    let c = s.canvas.borrow();
    c.pinned && !c.live_pin && !s.is_art() && s.resolved_display.borrow().is_none()
}

pub(super) fn static_pin_ready(s: &super::State) -> bool {
    let c = s.canvas.borrow();
    static_pin(s)
        && c.minified.is_none()
        && c.image.is_some()
        && !s.group_locked.get()
        && !s.file_dialog.get()
        && !s.modals.blocked()
        && ready(s)
}

#[derive(Clone, Copy, PartialEq)]
enum Rulers {
    Output(u64),
    Overlay(u64, bool),
}

#[derive(Clone)]
pub(super) struct Stamp {
    document: DocumentStamp,
    display: Option<Arc<()>>,
    opacity: f32,
    style: super::export::style::Snapshot,
    rulers: Option<Rulers>,
    translation: Option<Arc<()>>,
    spotlight_hydrated: bool,
}
fn translation_id(canvas: &Canvas, frame: Option<&Frame>) -> Option<Arc<()>> {
    super::translation_layer::visible(canvas, frame).map(|t| t.0.identity.clone())
}
fn same_id(a: Option<&Arc<()>>, b: Option<&Arc<()>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
impl Stamp {
    pub fn same(&self, other: &Self) -> bool {
        self.document.same_version(&other.document)
            && self.opacity == other.opacity
            && self.style == other.style
            && self.rulers == other.rulers
            && self.spotlight_hydrated == other.spotlight_hydrated
            && same_id(self.translation.as_ref(), other.translation.as_ref())
            && match (&self.display, &other.display) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
    pub fn capture(canvas: &Canvas, frame: Option<&Frame>) -> Self {
        Self {
            document: canvas.editor.document_stamp(),
            display: frame.map(|frame| frame.identity.clone()),
            opacity: canvas.normal_opacity,
            style: super::export::style::Snapshot::capture_with_frame(canvas, frame),
            translation: translation_id(canvas, frame),
            rulers: frame
                .is_none()
                .then_some(Rulers::Output(canvas.ruler.list.output_revision)),
            spotlight_hydrated: canvas.editor.spotlight_blur_image().is_some(),
        }
    }
    /// The parked/moving pin can display local-only rulers; its cache is not an output.
    pub fn presentation(canvas: &Canvas, frame: Option<&Frame>) -> Self {
        let mut stamp = Self::capture(canvas, frame);
        stamp.rulers = frame.is_none().then_some(Rulers::Overlay(
            canvas.ruler.list.overlay_revision,
            canvas.ruler.enabled,
        ));
        stamp
    }
    pub fn geometry(canvas: &Canvas) -> Self {
        let mut stamp = Self::capture(canvas, None);
        stamp.rulers = None;
        stamp
    }
    pub fn matches(&self, canvas: &Canvas, frame: Option<&Frame>) -> bool {
        self.document.matches(&canvas.editor)
            && self.opacity == canvas.normal_opacity
            && self.style == super::export::style::Snapshot::capture_with_frame(canvas, frame)
            && same_id(
                self.translation.as_ref(),
                translation_id(canvas, frame).as_ref(),
            )
            && self.rulers.is_none_or(|r| match r {
                Rulers::Output(revision) => revision == canvas.ruler.list.output_revision,
                Rulers::Overlay(revision, enabled) => {
                    revision == canvas.ruler.list.overlay_revision
                        && enabled == canvas.ruler.enabled
                }
            })
            && self.spotlight_hydrated == canvas.editor.spotlight_blur_image().is_some()
            && settled(canvas)
            && match (&self.display, frame) {
                (None, None) => true,
                (Some(identity), Some(frame)) => {
                    Arc::ptr_eq(identity, &frame.identity) && frame.current_producer()
                }
                _ => false,
            }
    }
}
/// Explicit user image exports only. Ordinary capture remains safe for clipboard/AI snapshots.
pub(super) fn output(canvas: &Canvas, frame: Option<&Frame>) -> Option<(Image, Editor)> {
    let (image, mut editor) = capture(canvas, frame)?;
    if frame.is_none() {
        super::pixel_ruler_hud::append_output(canvas, &mut editor).ok()?;
    }
    Some((image, editor))
}
pub(super) fn capture(canvas: &Canvas, frame: Option<&Frame>) -> Option<(Image, Editor)> {
    if !settled(canvas) {
        return None;
    }
    if let Some(frame) = frame {
        if !frame.current_producer() {
            return None;
        }
        Some((
            frame.image.clone(),
            frame
                .editor
                .as_deref()
                .map(Editor::export_snapshot)
                .unwrap_or_default(),
        ))
    } else {
        Some((
            canvas.image.as_ref()?.clone(),
            canvas.editor.export_snapshot(),
        ))
    }
}

/// Share dimension admission with PNG composition; no editor-history or image-buffer cloning.
pub(super) fn dimensions(canvas: &Canvas, frame: Option<&Frame>) -> Option<(u32, u32)> {
    if let Some(frame) = frame {
        super::export::dimensions(&frame.image, frame.editor.as_deref()).ok()
    } else {
        super::export::dimensions(canvas.image.as_ref()?, Some(&canvas.editor)).ok()
    }
}
