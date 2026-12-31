//! OCR source colors are sampled once when fitting the edit. Keep the plan in
//! source pixels so both the live EDIT and frozen export can use the same runs.
use super::{clip, PixelRect, Rgb, Source};
use crate::desktop::translation_layer_paint::{rgba, transformed};
use otter_core::translation_color_fit::ocr;
use std::ops::Range;
use windows::{
    core::Result,
    Win32::Graphics::{
        Direct2D::{ID2D1RenderTarget, ID2D1SolidColorBrush},
        DirectWrite::IDWriteTextLayout,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Region {
    columns: Range<usize>,
    rows: Range<usize>,
    color: Option<Rgb>,
    shift: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::desktop::translation_layer_paint) struct Inks(Vec<Region>);

impl Source {
    pub(super) fn inks(
        &self,
        text: &[u16],
        band: &Range<usize>,
        old_edge: impl Fn(usize) -> Result<Option<f32>>,
        new_edge: impl Fn(usize) -> Result<Option<f32>>,
    ) -> Result<Inks> {
        let runs = ocr::runs(&self.original, text, band, old_edge, new_edge, |span| {
            let l = span.start.min(self.rect.width);
            let r = span.end.min(self.rect.width);
            let rect = PixelRect {
                x: self.rect.x + l,
                width: r.saturating_sub(l),
                ..self.rect
            };
            ocr::sample(&self.pixels, self.size.0 as usize, rect, self.paper)
        })?;
        Ok(Inks::regions(runs, self.width, self.rect.height))
    }

    // Linearize wrapped advances by row. A change of color can then be split
    // into at most two partial rows and one rectangle of whole rows.
    pub(super) unsafe fn wrapped_inks(
        &self,
        text: &[u16],
        layout: &IDWriteTextLayout,
        lines: usize,
        old_edge: impl Fn(usize) -> Result<Option<f32>>,
    ) -> Result<Inks> {
        let end = self.width * lines;
        self.inks(text, &(0..end), old_edge, |at| {
            if at == text.len() {
                return Ok(Some(end as f32));
            }
            let mut hit = Default::default();
            let (mut x, mut y) = (0., 0.);
            layout.HitTestTextPosition(at as u32, false, &mut x, &mut y, &mut hit)?;
            let row = (y / self.rect.height as f32).round();
            Ok((hit.textPosition == at as u32 && hit.bidiLevel == 0)
                .then_some(row * self.width as f32 + x.clamp(0., self.width as f32)))
        })
    }
}

impl Inks {
    pub(super) fn insert(
        &mut self,
        columns: Range<usize>,
        height: usize,
        color: Option<Rgb>,
        shift: i32,
    ) {
        self.0.push(Region {
            columns,
            rows: 0..height,
            color,
            shift,
        });
    }

    fn regions(runs: Vec<(Range<usize>, Rgb)>, width: usize, step: usize) -> Self {
        let mut regions = Vec::with_capacity(runs.len());
        for (span, color) in runs {
            let mut start = span.start;
            while start < span.end {
                let row = start / width;
                let end = if start % width == 0 && span.end - start >= width {
                    span.end - span.end % width
                } else {
                    span.end.min((row + 1) * width)
                };
                regions.push(Region {
                    columns: start % width..(end - 1) % width + 1,
                    rows: row * step..end.div_ceil(width) * step,
                    color: Some(color),
                    shift: 0,
                });
                start = end;
            }
        }
        Self(regions)
    }

    // The caller has already clipped to the edit and set the fallback color.
    // Device brushes stay with the caller, never in a frozen glyph plan.
    pub(in crate::desktop::translation_layer_paint) unsafe fn draw(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        [x, y]: [usize; 2],
        height: usize,
        draw: impl Fn() -> Result<()>,
    ) -> Result<()> {
        if self.0.is_empty() {
            return draw();
        }
        let saved = brush.GetColor();
        let result = self.0.iter().try_for_each(|region| {
            let top = region.rows.start;
            if top >= height {
                return Ok(());
            }
            let _clip = (self.0.len() > 1).then(|| {
                clip(
                    target,
                    &region.columns,
                    x,
                    y + top,
                    region.rows.end.min(height) - top,
                )
            });
            brush.SetColor(&region.color.map_or(saved, |rgb| rgba(rgb, saved.a)));
            if region.shift == 0 {
                draw()
            } else {
                // Clip in screenshot coordinates before translating the layout.
                transformed(target, [region.shift as f32, 0.], [1., 1.], &draw)
            }
        });
        brush.SetColor(&saved);
        result
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "translation_ocr_ink_tests.rs"]
mod tests;
