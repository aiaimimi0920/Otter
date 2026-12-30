//! Non-destructive Magic Eraser & 4-stage UI Simplify stroke payloads, history commits,
//! and budgeted display-patch hydration independent of the immutable base image.
use super::*;
use crate::tool_profiles::inpaint::MagicEraserMode;
use otter_core::{
    magic_inpaint::{inpaint_region, InpaintEngine, InpaintError, InpaintPatch, MaskShape},
    pixels::Pixels,
    translation_block_layout::PixelRect,
    ui_simplify::{render_placeholders, Placeholder, SimplifyPalette, SimplifyScope},
};
use std::sync::Arc;

#[path = "editor_inpaint_refill.rs"]
mod refill;
pub use refill::{sample_text_style, RefillHint};

#[derive(Clone, Debug)]
pub enum InpaintSpec {
    MagicEraser {
        mode: MagicEraserMode,
        engine: InpaintEngine,
        brush_size: f32,
        rect: Option<PixelRect>,
        points: Vec<[f32; 2]>,
    },
    Simplify {
        scope: SimplifyScope,
        palette: SimplifyPalette,
        granularity: u8,
        rect: PixelRect,
        placeholders: Vec<Placeholder>,
    },
}

#[derive(Clone, Debug)]
pub struct InpaintLayer {
    pub spec: InpaintSpec,
    pub patches: Vec<Arc<InpaintPatch>>,
}

impl InpaintLayer {
    pub fn from_magic(
        mode: MagicEraserMode,
        engine: InpaintEngine,
        brush_size: f32,
        rect: Option<PixelRect>,
        points: Vec<[f32; 2]>,
        patch: InpaintPatch,
    ) -> Self {
        Self {
            spec: InpaintSpec::MagicEraser {
                mode,
                engine,
                brush_size,
                rect,
                points,
            },
            patches: vec![Arc::new(patch)],
        }
    }

    pub fn from_simplify(
        scope: SimplifyScope,
        palette: SimplifyPalette,
        granularity: u8,
        rect: PixelRect,
        placeholders: Vec<Placeholder>,
        patches: Vec<InpaintPatch>,
    ) -> Self {
        Self {
            spec: InpaintSpec::Simplify {
                scope,
                palette,
                granularity,
                rect,
                placeholders,
            },
            patches: patches.into_iter().map(Arc::new).collect(),
        }
    }
}

impl Editor {
    /// Commit a precomputed Magic Eraser or Simplify stroke into unified `EditHistory`.
    pub fn commit_inpaint(
        &mut self,
        tool: Tool,
        points: Vec<Point>,
        layer: InpaintLayer,
    ) -> Result<bool, EditError> {
        if !matches!(tool, Tool::MagicEraser | Tool::Simplify)
            || self.draft.is_some()
            || layer.patches.is_empty()
        {
            return Ok(false);
        }
        if self.elements.len() >= MAX_ELEMENTS
            || self.retained_points + points.len() > MAX_TOTAL_POINTS
        {
            return Err(EditError::BudgetExceeded);
        }
        for &p in &points {
            validate(p)?;
        }
        let stroke = Stroke {
            annotation_id: annotation_id::AnnotationId::new()?,
            tool,
            points,
            width: self.style.width(),
            color: self.style.color(),
            opacity: 1.0,
            fill: None,
            paint_alpha: self.style.paint_alpha(),
            corner_radius: 0.0,
            dash: self.style.dash(),
            sides: self.style.sides(),
            rotation: 0.0,
            arrow: false,
            brush_weights: Vec::new(),
            text: None,
            mosaic_cell: self.style.mosaic_cell(),
            mosaic_mode: self.style.mosaic_mode(),
            solid_mask: None,
            effect_rect: true,
            visual_clip: None,
            serial_arrow_tip: None,
            lens: None,
            blur: None,
            inpaint: Some(layer),
            group_id: None,
        };
        let index = self.elements.len();
        self.retained_points += stroke.points.len();
        self.elements.push(stroke);
        self.retained_points -= self.history.record(Entry::added(index));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }

    /// Append a restored Magic Eraser or Simplify stroke during sidecar deserialization.
    pub(crate) fn append_restored_inpaint(
        &mut self,
        tool: Tool,
        points: Vec<Point>,
        spec: InpaintSpec,
    ) -> Result<(), EditError> {
        if self.elements.len() >= MAX_ELEMENTS
            || self.retained_points + points.len() > MAX_TOTAL_POINTS
        {
            return Err(EditError::BudgetExceeded);
        }
        let stroke = Stroke {
            annotation_id: annotation_id::AnnotationId::new()?,
            tool,
            points,
            width: self.style.width(),
            color: self.style.color(),
            opacity: 1.0,
            fill: None,
            paint_alpha: self.style.paint_alpha(),
            corner_radius: 0.0,
            dash: self.style.dash(),
            sides: self.style.sides(),
            rotation: 0.0,
            arrow: false,
            brush_weights: Vec::new(),
            text: None,
            mosaic_cell: self.style.mosaic_cell(),
            mosaic_mode: self.style.mosaic_mode(),
            solid_mask: None,
            effect_rect: true,
            visual_clip: None,
            serial_arrow_tip: None,
            lens: None,
            blur: None,
            inpaint: Some(InpaintLayer {
                spec,
                patches: Vec::new(),
            }),
            group_id: None,
        };
        self.retained_points += stroke.points.len();
        self.elements.push(stroke);
        Ok(())
    }

    /// Re-render cached patches for any restored `MagicEraser` / `Simplify` strokes lacking pixels.
    pub fn hydrate_inpaint(
        &mut self,
        base: &Pixels,
        size: (u32, u32),
        cancelled: impl Fn() -> bool,
    ) -> Result<(), InpaintError> {
        // Publish only a complete set: an unrendered repair exposes the original pixels.
        let mut pending = Vec::new();
        for stroke in &mut self.elements {
            let Some(layer) = stroke.inpaint.as_mut() else {
                continue;
            };
            if !layer.patches.is_empty() {
                continue;
            }
            if cancelled() {
                return Err(InpaintError::Cancelled);
            }
            let patches = match &layer.spec {
                InpaintSpec::MagicEraser {
                    mode,
                    engine,
                    brush_size,
                    rect,
                    points,
                } => {
                    let shape = match (mode, rect) {
                        (MagicEraserMode::Rect, Some(r)) => MaskShape::Rect(*r),
                        (MagicEraserMode::Brush, _) if !points.is_empty() => MaskShape::Brush {
                            points: points.clone(),
                            radius: brush_size * 0.5,
                        },
                        _ => return Err(InpaintError::Geometry),
                    };
                    vec![inpaint_region(base, size, &shape, *engine, &cancelled)?]
                }
                InpaintSpec::Simplify {
                    scope,
                    rect,
                    placeholders,
                    ..
                } => render_placeholders(base, size, *rect, *scope, placeholders)?,
            };
            pending.push((layer, patches));
        }
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for (layer, patches) in pending {
            layer.patches = patches.into_iter().map(Arc::new).collect();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "editor_inpaint_tests.rs"]
mod tests;
