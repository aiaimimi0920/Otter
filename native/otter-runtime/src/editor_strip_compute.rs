//! Background worker computation for `StripPlan`: CropView convergence, base/annotation pixel transforms,
//! vector updates, and cached `BlurImage` recomputation at the new dimensions.
use super::{StripFill, StripOp, StripPlan};
use crate::{
    blur::{BlurError, Region},
    blur_image::BlurImage,
    editor::{Stroke, Tool},
    editor_strip_vectors::{self, VectorStripOp},
    erase_layers::Layers,
    pixels::Pixels,
    raster_strip::{self, StripError},
    raster_strip_sample,
    raster_strip_sample::StripView,
};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};

impl StripPlan {
    /// Background computation: materialize visible crop if present, transform base/annotations/vectors,
    /// and recompute cached `BlurImage` textures at the new dimensions.
    #[inline(never)]
    pub fn compute_atomic(mut self, cancel: &AtomicBool) -> Result<Self, BlurError> {
        if cancel.load(Ordering::Acquire) {
            return Err(BlurError::Cancelled);
        }
        let check = crate::blur::cancel_check(cancel);
        let (vis_size, vis_base, vis_ann) =
            extract_visible_atomic(&self.source, self.view, cancel)?;
        let (new_layers, vec_op) =
            apply_layers(vis_size, &vis_base, vis_ann.as_ref(), self.op, &check)?;
        let mut next_elements = self.prepare_strip_vectors(vec_op)?;
        self.result_spotlight_blur = recompute_blurs_atomic(
            &new_layers,
            &mut next_elements,
            self.spotlight_blur_px,
            cancel,
        )?;
        if cancel.load(Ordering::Acquire) {
            return Err(BlurError::Cancelled);
        }
        self.result_layers = Some(new_layers);
        self.result_elements = next_elements;
        self.prepared = true;
        Ok(self)
    }

    pub fn compute(mut self, cancelled: impl Fn() -> bool) -> Result<Self, BlurError> {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        let (vis_size, vis_base, vis_ann) = extract_visible(&self.source, self.view, &cancelled)?;
        let (new_layers, vec_op) =
            apply_layers(vis_size, &vis_base, vis_ann.as_ref(), self.op, &cancelled)?;
        let mut next_elements = self.prepare_strip_vectors(vec_op)?;
        self.result_spotlight_blur = recompute_blurs(
            &new_layers,
            &mut next_elements,
            self.spotlight_blur_px,
            &cancelled,
        )?;
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        self.result_layers = Some(new_layers);
        self.result_elements = next_elements;
        self.prepared = true;
        Ok(self)
    }

    fn prepare_strip_vectors(&mut self, vec_op: VectorStripOp) -> Result<Vec<Stroke>, BlurError> {
        self.elements = crate::editor_strip_clip::prepare_cropped_elements(
            &self.elements,
            self.has_crop.then_some(self.view.frame),
        )
        .map_err(|_| BlurError::InvalidInput)?;
        // Point-defined geometry can bake rotation exactly; classify and cut in world axes, not its local bbox.
        for stroke in &mut self.elements {
            if stroke.rotation != 0.0 && is_point_geometry(stroke) {
                let rot = crate::rotation::Rotation::new(
                    crate::rotation::center(&stroke.points),
                    stroke.rotation,
                );
                for point in &mut stroke.points {
                    *point = rot.apply(*point);
                }
                stroke.rotation = 0.0;
            }
        }
        editor_strip_vectors::transform_elements(
            &self.elements,
            (self.view.frame.x as f32, self.view.frame.y as f32),
            vec_op,
        )
        .map_err(|_| BlurError::InvalidInput)
    }
}

pub(in crate::editor) fn extract_visible_atomic(
    source: &Layers,
    view: StripView,
    cancel: &AtomicBool,
) -> Result<((u32, u32), Pixels, Option<(Pixels, (u32, u32))>), BlurError> {
    let check = crate::blur::cancel_check(cancel);
    let base = match view.direct_offset(source.size) {
        Some((0, 0)) if view.size == source.size => source.base.clone(),
        Some((x, y)) => raster_strip::extract_subrect(
            &source.base,
            source.size,
            raster_strip::SubRect {
                x,
                y,
                width: view.size.0,
                height: view.size.1,
            },
            &check,
        )
        .map_err(map_strip_error)?,
        None => crate::raster_projection::project_region_atomic(
            &source.base,
            source.size,
            view.size,
            view.base,
            cancel,
        )?,
    };
    let ann = source
        .annotations
        .as_ref()
        .map(|pixels| {
            let ann_dim = source.annotation_dimensions();
            if ann_dim == view.size
                && (view.frame.width, view.frame.height) == (ann_dim.0 as f64, ann_dim.1 as f64)
            {
                return Ok((pixels.clone(), view.size));
            }
            crate::raster_projection::project_region_atomic(
                pixels,
                ann_dim,
                view.size,
                view.annotation_mapping(ann_dim),
                cancel,
            )
            .map(|pixels| (pixels, view.size))
        })
        .transpose()?;
    Ok((view.size, base, ann))
}

pub(in crate::editor) fn recompute_blurs_atomic(
    new_layers: &Layers,
    elements: &mut [Stroke],
    spotlight_blur_px: u8,
    cancel: &AtomicBool,
) -> Result<Option<BlurImage>, BlurError> {
    if !elements.iter().any(|s| s.tool == Tool::Blur) && spotlight_blur_px == 0 {
        return Ok(None);
    }
    let composed = crate::raster_source::compose_atomic(new_layers, cancel)?;
    let size = new_layers.size;
    let region = Region {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    let mut cache = HashMap::<u32, BlurImage>::new();
    for stroke in elements {
        if stroke.tool != Tool::Blur {
            continue;
        }
        let strength = stroke
            .blur
            .as_ref()
            .ok_or(BlurError::InvalidInput)?
            .strength();
        let key = strength.to_bits();
        let image = if let Some(cached) = cache.get(&key) {
            cached.clone()
        } else {
            let prepared =
                BlurImage::prepare_atomic(&composed, size, region, strength, None, cancel)?;
            cache.insert(key, prepared.clone());
            prepared
        };
        stroke.blur = Some(image);
    }
    let spotlight_blur = if spotlight_blur_px > 0 {
        Some(BlurImage::prepare_spotlight_atomic(
            &composed,
            size,
            f32::from(spotlight_blur_px),
            None,
            cancel,
        )?)
    } else {
        None
    };
    Ok(spotlight_blur)
}

pub(in crate::editor) fn extract_visible(
    source: &Layers,
    view: StripView,
    cancelled: &impl Fn() -> bool,
) -> Result<((u32, u32), Pixels, Option<(Pixels, (u32, u32))>), BlurError> {
    let base = match view.direct_offset(source.size) {
        Some((0, 0)) if view.size == source.size => source.base.clone(),
        Some((x, y)) => raster_strip::extract_subrect(
            &source.base,
            source.size,
            raster_strip::SubRect {
                x,
                y,
                width: view.size.0,
                height: view.size.1,
            },
            cancelled,
        )
        .map_err(map_strip_error)?,
        None => crate::raster_projection::project_region_ref(
            &source.base,
            source.size,
            view.size,
            view.base,
            cancelled,
        )?,
    };
    let ann = source
        .annotations
        .as_ref()
        .map(|pixels| {
            let ann_dim = source.annotation_dimensions();
            if ann_dim == view.size
                && (view.frame.width, view.frame.height) == (ann_dim.0 as f64, ann_dim.1 as f64)
            {
                return Ok((pixels.clone(), view.size));
            }
            // Raster annotations always fill the visible logical frame, independently of base density.
            crate::raster_projection::project_region_ref(
                pixels,
                ann_dim,
                view.size,
                view.annotation_mapping(ann_dim),
                cancelled,
            )
            .map(|pixels| (pixels, view.size))
        })
        .transpose()?;
    Ok((view.size, base, ann))
}

fn apply_layers(
    vis_size: (u32, u32),
    vis_base: &Pixels,
    vis_ann: Option<&(Pixels, (u32, u32))>,
    op: StripOp,
    cancelled: &impl Fn() -> bool,
) -> Result<(Layers, VectorStripOp), BlurError> {
    let (new_size, new_base, new_ann, vec_op) = match op {
        StripOp::Cut {
            axis,
            start,
            end,
            seam_hint,
        } => {
            let (next_size, next_base) =
                raster_strip::cut_strip(vis_base, vis_size, axis, start, end, seam_hint, cancelled)
                    .map_err(map_strip_error)?;
            let next_ann = vis_ann
                .map(|(ann, ann_size)| {
                    raster_strip::cut_strip(ann, *ann_size, axis, start, end, false, cancelled)
                        .map_err(map_strip_error)
                })
                .transpose()?;
            (
                next_size,
                next_base,
                next_ann,
                VectorStripOp::Cut {
                    axis,
                    start: start as f32,
                    end: end as f32,
                },
            )
        }
        StripOp::Insert {
            axis,
            split,
            delta,
            fill,
        } => {
            let bgra = match fill {
                StripFill::Sampled => {
                    raster_strip_sample::sample_edge_color(vis_base, vis_size, axis, split)
                }
                StripFill::Solid(color) => color,
                StripFill::Transparent => [0, 0, 0, 0],
            };
            let (next_size, next_base) =
                raster_strip::insert_strip(vis_base, vis_size, axis, split, delta, bgra, cancelled)
                    .map_err(map_strip_error)?;
            let next_ann = vis_ann
                .map(|(ann, ann_size)| {
                    raster_strip::insert_strip(
                        ann,
                        *ann_size,
                        axis,
                        split,
                        delta,
                        [0, 0, 0, 0],
                        cancelled,
                    )
                    .map_err(map_strip_error)
                })
                .transpose()?;
            (
                next_size,
                next_base,
                next_ann,
                VectorStripOp::Insert {
                    axis,
                    split: split as f32,
                    delta: delta as f32,
                },
            )
        }
    };
    let (annotation_size, annotations) = match new_ann {
        Some((ann_size, pixels)) => ((ann_size != new_size).then_some(ann_size), Some(pixels)),
        None => (None, None),
    };
    Ok((
        Layers {
            annotation_size,
            size: new_size,
            base: new_base,
            annotations,
        },
        vec_op,
    ))
}

pub(in crate::editor) fn recompute_blurs(
    new_layers: &Layers,
    elements: &mut [Stroke],
    spotlight_blur_px: u8,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<BlurImage>, BlurError> {
    if !elements.iter().any(|s| s.tool == Tool::Blur) && spotlight_blur_px == 0 {
        return Ok(None);
    }
    let composed = crate::raster_source::compose_ref(new_layers, cancelled)?;
    let size = new_layers.size;
    let region = Region {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    let mut cache = HashMap::<u32, BlurImage>::new();
    for stroke in elements {
        if stroke.tool != Tool::Blur {
            continue;
        }
        let strength = stroke
            .blur
            .as_ref()
            .ok_or(BlurError::InvalidInput)?
            .strength();
        let key = strength.to_bits();
        let image = if let Some(cached) = cache.get(&key) {
            cached.clone()
        } else {
            let prepared =
                BlurImage::prepare_ref(&composed, size, region, strength, None, cancelled)?;
            cache.insert(key, prepared.clone());
            prepared
        };
        stroke.blur = Some(image);
    }
    let spotlight_blur = if spotlight_blur_px > 0 {
        Some(BlurImage::prepare_spotlight_ref(
            &composed,
            size,
            f32::from(spotlight_blur_px),
            None,
            cancelled,
        )?)
    } else {
        None
    };
    Ok(spotlight_blur)
}

fn is_point_geometry(s: &Stroke) -> bool {
    use Tool::*;
    s.effect_rect
        || matches!(
            s.tool,
            Brush | Paintbrush | Highlighter | Mosaic | Blur | Line | Arrow | Bezier | Polyline
        )
}

pub(in crate::editor) fn map_strip_error(err: StripError) -> BlurError {
    match err {
        StripError::Cancelled => BlurError::Cancelled,
        StripError::BudgetExceeded | StripError::DimensionLimit => BlurError::BudgetExceeded,
        StripError::InvalidInput | StripError::TooSmall => BlurError::InvalidInput,
    }
}
