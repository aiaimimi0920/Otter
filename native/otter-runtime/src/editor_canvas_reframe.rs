//! Outward-expanding / mixed canvas reframe transaction (`ReframePlan`): synthesizes four-edge padded
//! `Layers`, translates all vector strokes and callout anchors by `(-L, -T)`, and commits via `Entry::document`.
use super::super::*;
use super::strip::{
    extract_visible, extract_visible_atomic, map_strip_error, recompute_blurs,
    recompute_blurs_atomic, StripFill,
};
use crate::{
    blur::BlurError,
    edit_history::Document,
    erase_layers::Layers,
    raster_reframe::{self, EdgeColors, IntRect},
    raster_strip::MAX_STRIP_EDGE,
    raster_strip_sample::StripView,
    viewport::checked_image_bytes,
};
use std::sync::Arc;

pub struct ReframePlan {
    identity: Arc<()>,
    revision: u64,
    source: Layers,
    view: StripView,
    rect: IntRect,
    fill: StripFill,
    result_elements: Vec<Stroke>,
    result_layers: Option<Layers>,
    spotlight_blur_px: u8,
    result_spotlight_blur: Option<crate::blur_image::BlurImage>,
    prepared: bool,
}

impl ReframePlan {
    pub fn origin_delta(&self) -> (i32, i32) {
        (self.rect.left, self.rect.top)
    }

    pub fn requires_effect_compute(&self) -> bool {
        if self.result_elements.iter().any(|s| s.tool == Tool::Blur) || self.spotlight_blur_px > 0 {
            return true;
        }
        let in_px = u64::from(self.view.size.0) * u64::from(self.view.size.1);
        let layers = 1 + u64::from(self.source.annotations.is_some());
        self.rect
            .dimensions()
            .is_none_or(|(w, h)| (in_px + u64::from(w) * u64::from(h)) * layers > 8_388_608)
    }

    #[inline(never)]
    pub fn compute_atomic(
        mut self,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, BlurError> {
        use std::sync::atomic::Ordering;
        if cancel.load(Ordering::Acquire) {
            return Err(BlurError::Cancelled);
        }
        let check = crate::blur::cancel_check(cancel);
        let (vis_size, vis_base, vis_ann) =
            extract_visible_atomic(&self.source, self.view, cancel)?;
        let colors = match self.fill {
            StripFill::Sampled => EdgeColors::sample_direct(&vis_base, vis_size, self.rect),
            StripFill::Solid(bgra) => EdgeColors::uniform(bgra),
            StripFill::Transparent => EdgeColors::uniform([0, 0, 0, 0]),
        };
        let (new_size, new_base) =
            raster_reframe::reframe(&vis_base, vis_size, self.rect, colors, &check)
                .map_err(map_strip_error)?;
        let new_ann = vis_ann
            .as_ref()
            .map(|(ann, ann_size)| {
                raster_reframe::reframe(
                    ann,
                    *ann_size,
                    self.rect,
                    EdgeColors::uniform([0, 0, 0, 0]),
                    &check,
                )
                .map_err(map_strip_error)
            })
            .transpose()?;
        let (annotation_size, annotations) = match new_ann {
            Some((ann_size, pixels)) => ((ann_size != new_size).then_some(ann_size), Some(pixels)),
            None => (None, None),
        };
        let new_layers = Layers {
            annotation_size,
            size: new_size,
            base: new_base,
            annotations,
        };
        self.result_spotlight_blur = recompute_blurs_atomic(
            &new_layers,
            &mut self.result_elements,
            self.spotlight_blur_px,
            cancel,
        )?;
        if cancel.load(Ordering::Acquire) {
            return Err(BlurError::Cancelled);
        }
        self.result_layers = Some(new_layers);
        self.prepared = true;
        Ok(self)
    }

    pub fn compute(mut self, cancelled: impl Fn() -> bool) -> Result<Self, BlurError> {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        let (vis_size, vis_base, vis_ann) = extract_visible(&self.source, self.view, &cancelled)?;
        let colors = match self.fill {
            StripFill::Sampled => EdgeColors::sample_direct(&vis_base, vis_size, self.rect),
            StripFill::Solid(bgra) => EdgeColors::uniform(bgra),
            StripFill::Transparent => EdgeColors::uniform([0, 0, 0, 0]),
        };
        let (new_size, new_base) =
            raster_reframe::reframe(&vis_base, vis_size, self.rect, colors, &cancelled)
                .map_err(map_strip_error)?;
        let new_ann = vis_ann
            .as_ref()
            .map(|(ann, ann_size)| {
                raster_reframe::reframe(
                    ann,
                    *ann_size,
                    self.rect,
                    EdgeColors::uniform([0, 0, 0, 0]),
                    &cancelled,
                )
                .map_err(map_strip_error)
            })
            .transpose()?;
        let (annotation_size, annotations) = match new_ann {
            Some((ann_size, pixels)) => ((ann_size != new_size).then_some(ann_size), Some(pixels)),
            None => (None, None),
        };
        let new_layers = Layers {
            annotation_size,
            size: new_size,
            base: new_base,
            annotations,
        };
        self.result_spotlight_blur = recompute_blurs(
            &new_layers,
            &mut self.result_elements,
            self.spotlight_blur_px,
            &cancelled,
        )?;
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        self.result_layers = Some(new_layers);
        self.prepared = true;
        Ok(self)
    }
}

impl Editor {
    /// Prepare a canvas reframe transaction when any edge extends beyond `[0..W_vis, 0..H_vis]`.
    pub fn prepare_reframe(
        &self,
        rect: IntRect,
        fill: StripFill,
    ) -> Result<Option<ReframePlan>, EditError> {
        if self.draft.is_some() || self.pin_layers.is_some() {
            return Ok(None);
        }
        let source = self.raster.as_ref().ok_or(EditError::InvalidPoint)?.clone();
        let view = self.strip_view().ok_or(EditError::BudgetExceeded)?;
        if rect.is_full(view.size) {
            return Ok(None);
        }
        let (out_w, out_h) = rect.dimensions().ok_or(EditError::InvalidPoint)?;
        if out_w < 4 || out_h < 4 {
            return Ok(None);
        }
        if out_w > MAX_STRIP_EDGE
            || out_h > MAX_STRIP_EDGE
            || checked_image_bytes(out_w, out_h).is_none()
        {
            return Err(EditError::BudgetExceeded);
        }
        let visible_elements =
            crate::editor_strip_clip::prepare_cropped_elements(&self.elements, Some(view.frame))?;
        let extra: usize = visible_elements.iter().map(|s| s.points.len()).sum();
        if visible_elements.len() > MAX_ELEMENTS
            || self
                .retained_points
                .checked_add(extra)
                .is_none_or(|total| total > MAX_TOTAL_POINTS)
        {
            return Err(EditError::BudgetExceeded);
        }
        let dx = (-view.frame.x - f64::from(rect.left)) as f32;
        let dy = (-view.frame.y - f64::from(rect.top)) as f32;
        let mut result_elements = Vec::with_capacity(visible_elements.len());
        for stroke in &visible_elements {
            result_elements.push(shift_stroke(stroke, dx, dy)?);
        }
        Ok(Some(ReframePlan {
            identity: self.identity.clone(),
            revision: self.revision,
            source,
            view,
            rect,
            fill,
            result_elements,
            result_layers: None,
            spotlight_blur_px: self.spotlight.blur_px,
            result_spotlight_blur: None,
            prepared: false,
        }))
    }

    /// Atomically swap reframed `Layers` and shifted annotations into history via `Entry::document`.
    pub fn commit_reframe(&mut self, plan: ReframePlan) -> Result<bool, EditError> {
        if !plan.prepared
            || self.pin_layers.is_some()
            || !Arc::ptr_eq(&self.identity, &plan.identity)
            || self.revision != plan.revision
            || self.draft.is_some()
            || !self
                .raster
                .as_ref()
                .is_some_and(|current| current.same_storage(&plan.source))
        {
            return Ok(false);
        }
        let Some(new_layers) = plan.result_layers else {
            return Ok(false);
        };
        let next_points: usize = plan.result_elements.iter().map(|s| s.points.len()).sum();
        if plan.result_elements.len() > MAX_ELEMENTS
            || self
                .retained_points
                .checked_add(next_points)
                .is_none_or(|total| total > MAX_TOTAL_POINTS)
        {
            return Err(EditError::BudgetExceeded);
        }
        let next_spotlight = SpotlightState {
            blur_image: plan.result_spotlight_blur,
            ..self.spotlight.clone()
        };
        let previous = Document {
            elements: std::mem::replace(&mut self.elements, plan.result_elements),
            serial: self.serial_count,
            raster: std::mem::replace(&mut self.raster, Some(new_layers)),
            crop: self.crop.take(),
            logical_size: self.logical_size.take(),
            mirror: self.mirror,
            spotlight: std::mem::replace(&mut self.spotlight, next_spotlight),
            scene: self.scene.clone(),
        };
        self.retained_points += next_points;
        self.retained_points -= self.history.record(Entry::document(previous));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }
}

fn shift_stroke(src: &Stroke, dx: f32, dy: f32) -> Result<Stroke, EditError> {
    let mut next = src.clone();
    if let Some(mut clip) = src.visual_clip() {
        clip.x += f64::from(dx);
        clip.y += f64::from(dy);
        next.set_visual_clip(clip)?;
    }
    for p in &mut next.points {
        p.x += dx;
        p.y += dy;
        validate(*p)?;
    }
    if let Some(text) = &src.text {
        if let Some(tip) = text.callout() {
            let next_tip = Point {
                x: tip.x + dx,
                y: tip.y + dy,
            };
            validate(next_tip)?;
            let mut next_curve = Vec::with_capacity(text.curve().len());
            for &pt in text.curve() {
                let shifted = Point {
                    x: pt.x + dx,
                    y: pt.y + dy,
                };
                validate(shifted)?;
                next_curve.push(shifted);
            }
            next.text = Some(
                text.clone()
                    .with_callout(next_tip)
                    .ok_or(EditError::InvalidPoint)?
                    .with_curve(&next_curve)
                    .ok_or(EditError::InvalidPoint)?,
            );
        }
    }
    Ok(next)
}

#[cfg(test)]
#[path = "editor_reframe_rotate_tests.rs"]
mod tests;
