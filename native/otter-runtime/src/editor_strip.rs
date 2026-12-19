//! StripCut and StripInsert document transactions: prepare snapshots on UI thread and commit atomically via `Entry::document`.
use super::super::*;
use crate::{
    edit_history::Document,
    erase_layers::Layers,
    raster_strip::{self, Axis},
    raster_strip_sample::StripView,
    viewport::checked_image_bytes,
};
use std::sync::Arc;

#[path = "editor_strip_compute.rs"]
mod compute;
pub(in crate::editor) use compute::{
    extract_visible, extract_visible_atomic, map_strip_error, recompute_blurs,
    recompute_blurs_atomic,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripFill {
    Sampled,
    /// Premultiplied BGRA color (e.g. `[b, g, r, 255]` for opaque solid fill).
    Solid([u8; 4]),
    Transparent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripOp {
    Cut {
        axis: Axis,
        start: u32,
        end: u32,
        seam_hint: bool,
    },
    Insert {
        axis: Axis,
        split: u32,
        delta: u32,
        fill: StripFill,
    },
}

pub struct StripPlan {
    identity: Arc<()>,
    revision: u64,
    source: Layers,
    view: StripView,
    has_crop: bool,
    op: StripOp,
    elements: Vec<Stroke>,
    result_layers: Option<Layers>,
    result_elements: Vec<Stroke>,
    spotlight_blur_px: u8,
    result_spotlight_blur: Option<crate::blur_image::BlurImage>,
    prepared: bool,
}

impl StripPlan {
    pub fn requires_effect_compute(&self) -> bool {
        if self.elements.iter().any(|s| s.tool == Tool::Blur) || self.spotlight_blur_px > 0 {
            return true;
        }
        let (vw, vh) = (u64::from(self.view.size.0), u64::from(self.view.size.1));
        let out_px = match self.op {
            StripOp::Cut {
                axis, start, end, ..
            } => {
                let d = u64::from(end.saturating_sub(start));
                if axis == Axis::Horizontal {
                    vw * vh.saturating_sub(d)
                } else {
                    vw.saturating_sub(d) * vh
                }
            }
            StripOp::Insert { axis, delta, .. } => {
                let d = u64::from(delta);
                if axis == Axis::Horizontal {
                    vw * (vh + d)
                } else {
                    (vw + d) * vh
                }
            }
        };
        let layers = 1 + u64::from(self.source.annotations.is_some());
        (vw * vh + out_px) * layers > 8_388_608
    }
}

impl Editor {
    pub fn strip_view(&self) -> Option<StripView> {
        let size = self.raster.as_ref()?.size;
        let frame = self.annotation_frame().or_else(|| self.visible_frame())?;
        StripView::new(frame, size, self.raster_base_projection())
    }

    /// A preview target must never upload a full-size blur texture. Other vector values stay in document coordinates.
    pub fn strip_preview_snapshot(&self) -> Result<Self, crate::blur::BlurError> {
        use crate::{blur::BlurError, blur_image::BlurImage};
        let mut snapshot = self.export_snapshot();
        let mut sampled = std::collections::BTreeMap::new();
        for stroke in &mut snapshot.elements {
            let Some(image) = &stroke.blur else { continue };
            let scale = (720.0 / image.width() as f64)
                .min(1120.0 / image.height() as f64)
                .min(1.0);
            let size = (
                (image.width() as f64 * scale).round().max(1.0) as u32,
                (image.height() as f64 * scale).round().max(1.0) as u32,
            );
            let frame = crate::crop_geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: size.0 as f64,
                height: size.1 as f64,
            };
            let key = (
                image.pixels().as_ptr() as usize,
                image.width(),
                image.height(),
                size,
            );
            let pixels = if let Some(pixels) = sampled.get(&key) {
                crate::pixels::Pixels::clone(pixels)
            } else {
                let pixels = crate::raster_projection::project_atomic(
                    image.pixels(),
                    (image.width(), image.height()),
                    size,
                    frame,
                    &crate::blur::NEVER_CANCEL,
                )?;
                sampled.insert(key, pixels.clone());
                pixels
            };
            let mut small = BlurImage::with_strength(size.0, size.1, pixels, image.strength())
                .and_then(|b| b.with_frame(image.frame()))
                .ok_or(BlurError::InvalidInput)?;
            if let Some(clip) = image.effect_clip() {
                small = small
                    .with_effect_clip(clip)
                    .and_then(|b| b.with_effect_mask_scale(image.effect_mask_scale()))
                    .ok_or(BlurError::InvalidInput)?;
            }
            stroke.blur = Some(small);
        }
        if let Some(image) = &snapshot.spotlight.blur_image {
            let scale = (720.0 / image.width() as f64)
                .min(1120.0 / image.height() as f64)
                .min(1.0);
            let size = (
                (image.width() as f64 * scale).round().max(1.0) as u32,
                (image.height() as f64 * scale).round().max(1.0) as u32,
            );
            let frame = crate::crop_geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: size.0 as f64,
                height: size.1 as f64,
            };
            let key = (
                image.pixels().as_ptr() as usize,
                image.width(),
                image.height(),
                size,
            );
            let pixels = if let Some(pixels) = sampled.get(&key) {
                crate::pixels::Pixels::clone(pixels)
            } else {
                crate::raster_projection::project_atomic(
                    image.pixels(),
                    (image.width(), image.height()),
                    size,
                    frame,
                    &crate::blur::NEVER_CANCEL,
                )?
            };
            let small = BlurImage::with_strength(size.0, size.1, pixels, image.strength())
                .and_then(|b| b.with_frame(image.frame()))
                .ok_or(BlurError::InvalidInput)?;
            snapshot.spotlight.blur_image = Some(small);
        }
        Ok(snapshot)
    }

    /// Snapshot document identity, layers, and vectors on UI thread without copying base pixels.
    pub fn prepare_strip(&self, op: StripOp) -> Result<Option<StripPlan>, EditError> {
        if self.draft.is_some() || self.pin_layers.is_some() {
            return Ok(None);
        }
        let source = self.raster.as_ref().ok_or(EditError::InvalidPoint)?.clone();
        let view = self.strip_view().ok_or(EditError::BudgetExceeded)?;
        let vis_size = view.size;

        let clamped_op = match op {
            StripOp::Cut {
                axis,
                start,
                end,
                seam_hint,
            } => {
                let Some((s, e)) =
                    raster_strip::clamp_cut_range(axis_len(vis_size, axis), start, end)
                else {
                    return Ok(None);
                };
                StripOp::Cut {
                    axis,
                    start: s,
                    end: e,
                    seam_hint,
                }
            }
            StripOp::Insert {
                axis,
                split,
                delta,
                fill,
            } => {
                if delta < raster_strip::MIN_STRIP_SPAN {
                    return Ok(None);
                }
                let (s, d) =
                    raster_strip::clamp_insert_range(axis_len(vis_size, axis), split, delta)
                        .ok_or(EditError::BudgetExceeded)?;
                let next_size = if axis == Axis::Horizontal {
                    (vis_size.0, vis_size.1 + d)
                } else {
                    (vis_size.0 + d, vis_size.1)
                };
                if checked_image_bytes(next_size.0, next_size.1).is_none() {
                    return Err(EditError::BudgetExceeded);
                }
                StripOp::Insert {
                    axis,
                    split: s,
                    delta: d,
                    fill,
                }
            }
        };

        Ok(Some(StripPlan {
            identity: self.identity.clone(),
            revision: self.revision,
            source,
            view,
            has_crop: self.crop.is_some(),
            op: clamped_op,
            elements: self.elements.clone(),
            result_layers: None,
            result_elements: Vec::new(),
            spotlight_blur_px: self.spotlight.blur_px,
            result_spotlight_blur: None,
            prepared: false,
        }))
    }

    /// Atomically swap document state and record one `Entry::document` history step.
    pub fn commit_strip(&mut self, plan: StripPlan) -> Result<bool, EditError> {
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

fn axis_len(size: (u32, u32), axis: Axis) -> u32 {
    if axis == Axis::Horizontal {
        size.1
    } else {
        size.0
    }
}

#[cfg(test)]
#[path = "editor_strip_tests.rs"]
mod tests;
