//! Local receiver only. No encoder, relay or cached-frame fallback. The
//! caller cannot supply either an independent mask plane or readback pixels.
use super::*;
use crate::{
    desktop::{display_composition, image::Image},
    live_frames::Frame,
    live_texture::{self, Texture},
    pixels,
    viewport::{checked_image_bytes, Point},
};
use otter_core::solid_redact::{spans, Mask};
use std::{
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
};
pub(super) fn valid_rect(bounds: RECT, r: RECT) -> bool {
    r.left >= 0
        && r.top >= 0
        && r.left < r.right
        && r.top < r.bottom
        && Some(r.right) <= bounds.right.checked_sub(bounds.left)
        && Some(r.bottom) <= bounds.bottom.checked_sub(bounds.top)
}
fn conceal(image: &Image, rect: RECT) -> Option<Image> {
    let (w, h) = (image.width, image.height);
    let n = checked_image_bytes(w, h)?;
    if n != image.pixels.len() || n > crate::live_relay_frame::MAX_FRAME_BYTES {
        return None;
    }
    let mut lease = pixels::reserve(n)?;
    let mut data = Vec::new();
    data.try_reserve_exact(n).ok()?;
    if !lease.grow_to(data.capacity()) {
        return None;
    }
    data.extend_from_slice(&image.pixels);
    let point = |x, y| Point {
        x: x as f32,
        y: y as f32,
    };
    let (l, t, r, b) = (rect.left, rect.top, rect.right, rect.bottom);
    let mut hit = false;
    spans(
        (w, h),
        Mask::Quad([point(l, t), point(r, t), point(r, b), point(l, b)]),
        |y, x0, x1| {
            for p in data[((y as usize * w as usize + x0 as usize) * 4)
                ..((y as usize * w as usize + x1 as usize) * 4)]
                .chunks_exact_mut(4)
            {
                p.copy_from_slice(&[0, 0, 0, 255]);
                hit = true;
            }
        },
    )
    .ok()?;
    if !hit
        || data
            .chunks_exact(4)
            .any(|p| p[..3].iter().any(|c| *c > p[3]))
    {
        return None;
    }
    Some(Image {
        width: w,
        height: h,
        pixels: pixels::Pixels::from_reserved(data, lease),
    })
}
// This owner stays private until a trusted consumer exists. Holding it across
// a revoke does not confer read access to an earlier delivery.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Inbox {
    last: Option<Stamp>,
    latest: Option<(Rc<Rule>, Image)>,
}
fn whiteboard_ink_allowed(editor: &crate::editor::Editor) -> bool {
    editor.elements().len() <= super::ink::SHAPES
        && editor.elements().iter().all(|s| {
            matches!(
                s.tool,
                crate::editor::Tool::Paintbrush
                    | crate::editor::Tool::Arrow
                    | crate::editor::Tool::Rectangle
                    | crate::editor::Tool::SpotEllipse
            ) && s.points.len() <= super::ink::POINTS
                && s.brush_weights.len() <= super::ink::POINTS
                && s.text.is_none()
                && s.blur.is_none()
                && s.solid_mask.is_none()
                && !s.effect_rect
                && s.serial_arrow_tip.is_none()
                && s.lens.is_none()
        })
}
pub(super) fn current(board: &Board, rule: &Rc<Rule>) -> bool {
    let Some(panel) = board.region.as_ref() else {
        return false;
    };
    let ink = board.ink.borrow();
    !board.closed.get()
        && board.pass.get().is_none()
        && board.bounds == panel.selection.screen()
        && panel
            .rule
            .borrow()
            .as_ref()
            .is_some_and(|r| Rc::ptr_eq(r, rule))
        && rule.document.matches(&ink.editor)
        && ink.editor.layers().is_none()
        && ink.editor.draft().is_none()
        && whiteboard_ink_allowed(&ink.editor)
}
pub(super) struct Work {
    frame: Arc<Frame<Texture>>,
    size: [u32; 2],
    rect: RECT,
    editor: crate::editor::Editor,
}
impl Work {
    pub(super) fn prepare(
        board: &Board,
        frame: Arc<Frame<Texture>>,
        last: Option<&Stamp>,
    ) -> Option<Self> {
        let panel = board.region.as_ref()?;
        let rule = panel.rule.borrow().clone()?;
        let stamp = frame.resource.region_capture()?;
        let bounds = stamp.screen();
        let size = [
            u32::try_from(bounds.right.checked_sub(bounds.left)?).ok()?,
            u32::try_from(bounds.bottom.checked_sub(bounds.top)?).ok()?,
        ];
        if !current(board, &rule)
            || !panel.selection.same_selection(stamp)
            || stamp.captured_100ns() <= rule.after
            || !valid_rect(bounds, rule.rect)
            || last.is_some_and(|s| {
                s.same_selection(stamp) && s.captured_100ns() >= stamp.captured_100ns()
            })
            || [frame.resource.width, frame.resource.height] != size
        {
            return None;
        }
        let editor = board.ink.borrow().editor.export_overlay_snapshot();
        Some(Self {
            frame,
            editor,
            rect: rule.rect,
            size,
        })
    }
    pub(super) fn render(self, cancel: &AtomicBool) -> Option<Image> {
        let Self {
            frame,
            editor,
            rect,
            size,
        } = self;
        let raw = live_texture::readback::read(frame, cancel).ok()?;
        if [raw.width, raw.height] != size {
            return None;
        }
        let base = conceal(
            &Image {
                width: raw.width,
                height: raw.height,
                pixels: raw.pixels,
            },
            rect,
        )?;
        let painted = display_composition::compose(&base, &editor, cancel).ok()?;
        if [painted.width, painted.height] != size {
            return None;
        }
        conceal(&painted, rect)
    }
}
#[cfg(test)]
impl Inbox {
    pub(super) fn receive(
        &mut self,
        board: &Board,
        frame: Arc<Frame<Texture>>,
        cancel: &AtomicBool,
    ) -> Option<&Image> {
        self.receive_with(board, frame, cancel, || {})
    }
    fn receive_with(
        &mut self,
        board: &Board,
        frame: Arc<Frame<Texture>>,
        cancel: &AtomicBool,
        before_commit: impl FnOnce(),
    ) -> Option<&Image> {
        self.latest = None;
        let rule = board.region.as_ref()?.rule.borrow().clone()?;
        let stamp = frame.resource.region_capture()?.clone();
        let flat = Work::prepare(board, frame, self.last.as_ref())?.render(cancel)?;
        before_commit();
        if !current(board, &rule) || cancel.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        self.last = Some(stamp.clone());
        self.latest = Some((rule, flat));
        self.latest.as_ref().map(|(_, img)| img)
    }
    #[cfg(test)]
    pub(super) fn interrupt(
        &mut self,
        board: &Board,
        f: Arc<Frame<Texture>>,
        action: impl FnOnce(),
    ) -> bool {
        self.receive_with(board, f, &AtomicBool::new(false), action)
            .is_some()
    }
}
