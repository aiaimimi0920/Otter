//! Whole-image 90-degree rotation transaction (`Rotate90Plan`): UI pre-validates vectors/text metrics,
//! worker transposes rasters and recomputes `BlurImage`s, and `Entry::document` commits atomically.
use super::super::*;
use crate::{
    edit_history::Document,
    editor::crop::strip::{
        extract_visible, extract_visible_atomic, recompute_blurs, recompute_blurs_atomic,
    },
    editor::FlipError,
    erase_layers::Layers,
    raster_rotate90::{self, Turn90},
    raster_strip_sample::StripView,
    text_annotation::TextAnnotation,
};
use std::sync::Arc;

pub struct Rotate90Plan {
    identity: Arc<()>,
    revision: u64,
    source: Layers,
    view: StripView,
    turn: Turn90,
    result_elements: Vec<Stroke>,
    result_layers: Option<Layers>,
    spotlight_blur_px: u8,
    result_spotlight_blur: Option<crate::blur_image::BlurImage>,
    prepared: bool,
}

impl Rotate90Plan {
    pub fn requires_effect_compute(&self) -> bool {
        let px = u64::from(self.view.size.0) * u64::from(self.view.size.1);
        let layers = 1 + u64::from(self.source.annotations.is_some());
        self.result_elements.iter().any(|s| s.tool == Tool::Blur)
            || self.spotlight_blur_px > 0
            || px * 2 * layers > 8_388_608
    }

    #[inline(never)]
    pub fn compute_atomic(
        mut self,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, FlipError> {
        use std::sync::atomic::Ordering;
        if cancel.load(Ordering::Acquire) {
            return Err(FlipError::Blur(crate::blur::BlurError::Cancelled));
        }
        let (vis_size, vis_base, vis_ann) =
            extract_visible_atomic(&self.source, self.view, cancel).map_err(FlipError::Blur)?;
        let (annotation_size, annotations) = match vis_ann {
            Some((pixels, ann_size)) => ((ann_size != vis_size).then_some(ann_size), Some(pixels)),
            None => (None, None),
        };
        let visible_layers = Layers {
            annotation_size,
            size: vis_size,
            base: vis_base,
            annotations,
        };
        let rotated = raster_rotate90::layers_atomic(&visible_layers, self.turn, cancel)
            .map_err(map_rotate_err)?;
        self.result_spotlight_blur = recompute_blurs_atomic(
            &rotated,
            &mut self.result_elements,
            self.spotlight_blur_px,
            cancel,
        )
        .map_err(FlipError::Blur)?;
        if cancel.load(Ordering::Acquire) {
            return Err(FlipError::Blur(crate::blur::BlurError::Cancelled));
        }
        self.result_layers = Some(rotated);
        self.prepared = true;
        Ok(self)
    }

    pub fn compute(mut self, cancelled: impl Fn() -> bool) -> Result<Self, FlipError> {
        if cancelled() {
            return Err(FlipError::Blur(crate::blur::BlurError::Cancelled));
        }
        let (vis_size, vis_base, vis_ann) =
            extract_visible(&self.source, self.view, &cancelled).map_err(FlipError::Blur)?;
        let (annotation_size, annotations) = match vis_ann {
            Some((pixels, ann_size)) => ((ann_size != vis_size).then_some(ann_size), Some(pixels)),
            None => (None, None),
        };
        let visible_layers = Layers {
            annotation_size,
            size: vis_size,
            base: vis_base,
            annotations,
        };
        let rotated = raster_rotate90::layers(&visible_layers, self.turn, &cancelled)
            .map_err(map_rotate_err)?;
        self.result_spotlight_blur = recompute_blurs(
            &rotated,
            &mut self.result_elements,
            self.spotlight_blur_px,
            &cancelled,
        )
        .map_err(FlipError::Blur)?;
        if cancelled() {
            return Err(FlipError::Blur(crate::blur::BlurError::Cancelled));
        }
        self.result_layers = Some(rotated);
        self.prepared = true;
        Ok(self)
    }
}

impl Editor {
    /// Prepare a 90-degree rotation snapshot on the UI thread; unboxed free text uses pre-measured layout metrics.
    pub fn prepare_rotate90(
        &self,
        turn: Turn90,
        mut measure: impl FnMut(&TextAnnotation) -> Result<TextFlipMetrics, EditError>,
    ) -> Result<Option<Rotate90Plan>, FlipError> {
        if self.draft.is_some() || self.pin_layers.is_some() {
            return Ok(None);
        }
        let source = self
            .raster
            .as_ref()
            .ok_or(FlipError::Edit(EditError::InvalidPoint))?
            .clone();
        let view = self
            .strip_view()
            .ok_or(FlipError::Edit(EditError::BudgetExceeded))?;
        let visible_elements = crate::editor_strip_clip::prepare_cropped_elements(
            &self.elements,
            self.crop.as_ref().map(|_| view.frame),
        )
        .map_err(FlipError::Edit)?;
        let extra: usize = visible_elements.iter().map(|s| s.points.len()).sum();
        if visible_elements.len() > MAX_ELEMENTS
            || self
                .retained_points
                .checked_add(extra)
                .is_none_or(|total| total > MAX_TOTAL_POINTS)
        {
            return Err(FlipError::Edit(EditError::BudgetExceeded));
        }
        // Rotate around the materialized `view.size` pixel grid so fractional CropViews stay 1:1 aligned.
        let rot_frame = crate::crop_geometry::Rect {
            x: view.frame.x,
            y: view.frame.y,
            width: f64::from(view.size.0),
            height: f64::from(view.size.1),
        };
        let mut result_elements = Vec::with_capacity(visible_elements.len());
        for stroke in &visible_elements {
            let needs_metrics = stroke.tool == Tool::Text
                && stroke.text.as_ref().is_none_or(|t| t.geometry().is_none());
            let metrics = if needs_metrics {
                let text = stroke
                    .text
                    .as_ref()
                    .ok_or(FlipError::Edit(EditError::InvalidPoint))?;
                Some(measure(text).map_err(FlipError::Edit)?)
            } else {
                None
            };
            result_elements.push(
                stroke
                    .rotated90_with_text_metrics(rot_frame, turn, metrics)
                    .map_err(FlipError::Edit)?,
            );
        }
        Ok(Some(Rotate90Plan {
            identity: self.identity.clone(),
            revision: self.revision,
            source,
            view,
            turn,
            result_elements,
            result_layers: None,
            spotlight_blur_px: self.spotlight.blur_px,
            result_spotlight_blur: None,
            prepared: false,
        }))
    }

    /// Atomically commit rotated rasters and vector annotations as a single reversible `Entry::document`.
    pub fn commit_rotate90(&mut self, plan: Rotate90Plan) -> Result<bool, EditError> {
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

fn map_rotate_err(err: raster_rotate90::Error) -> FlipError {
    use crate::raster_flip::Error as FlipPx;
    FlipError::Pixels(match err {
        raster_rotate90::Error::InvalidInput => FlipPx::InvalidInput,
        raster_rotate90::Error::Cancelled => FlipPx::Cancelled,
        raster_rotate90::Error::BudgetExceeded => FlipPx::BudgetExceeded,
    })
}
