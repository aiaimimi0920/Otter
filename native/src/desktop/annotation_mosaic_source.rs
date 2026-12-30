//! Build a short-lived sampling view for one paint pass. Never reopen an original file.
use super::*;
use crate::{
    crop_geometry::Rect, image_projection::Projection, mosaic::pixelate::Source,
    stroke_style::MosaicMode,
};

pub(in crate::desktop) fn image<'a>(
    image: &'a crate::desktop::image::Image,
    projection: Option<Projection>,
    frame: Option<Rect>,
) -> Option<Source<'a>> {
    Source::new(
        &image.pixels,
        (image.width, image.height),
        projection,
        frame,
    )
}

pub(in crate::desktop) fn layers(editor: &Editor) -> Option<Source<'_>> {
    let raster = editor.layers()?;
    Source::new(
        &raster.base,
        raster.size,
        editor.raster_base_projection(),
        editor.annotation_frame(),
    )
}

pub(super) fn prepare<'a, 'b, 'r: 'a>(
    editor: &'a Editor,
    raster: &mut Option<RasterScene<'r>>,
    strokes: impl Iterator<Item = (usize, &'b Stroke, bool)>,
    preview: Preview<'_>,
    mosaic: bool,
) -> Option<Source<'a>> {
    if !mosaic
        || preview.translation_effects.is_some()
        || editor.layers().is_some_and(|l| l.annotations.is_some())
    {
        return None;
    }
    let base = match raster {
        Some(r) => r.source.take(),
        None => layers(editor),
    }?;
    protect(base, strokes, preview.offset)
}

/// Reject whole cells that could intersect a mask, including its antialiased edges.
/// Check all visible masks regardless of z order so reordering never exposes a source color.
fn protect<'a, 'b>(
    mut source: Source<'a>,
    strokes: impl Iterator<Item = (usize, &'b Stroke, bool)>,
    offset: Option<(usize, Point)>,
) -> Option<Source<'a>> {
    for (index, s, _) in strokes {
        if !matches!(
            s.tool,
            Tool::Mosaic | Tool::Blur | Tool::MagicEraser | Tool::Simplify
        ) {
            continue;
        }
        if offset.is_some_and(|(i, _)| i == index) {
            return None;
        }
        if s.tool == Tool::Mosaic && s.solid_mask.is_none() && s.mosaic_mode == MosaicMode::Pixelate
        {
            continue;
        }
        if s.rotation != 0. {
            return None;
        }
        if let Some(layer) = &s.inpaint {
            for patch in &layer.patches {
                let r = &patch.rect;
                source.protect(Rect {
                    x: r.x as f64 - 1.,
                    y: r.y as f64 - 1.,
                    width: r.width as f64 + 2.,
                    height: r.height as f64 + 2.,
                })?;
            }
            continue;
        }
        let p = s.points.first()?;
        let (mut left, mut top, mut right, mut bottom) = (p.x, p.y, p.x, p.y);
        for p in &s.points {
            left = left.min(p.x);
            top = top.min(p.y);
            right = right.max(p.x);
            bottom = bottom.max(p.y);
        }
        let pad = if s.effect_rect {
            1.
        } else {
            1. + f64::from(s.width) * 0.5
        };
        source.protect(Rect {
            x: f64::from(left) - pad,
            y: f64::from(top) - pad,
            width: f64::from(right - left) + 2. * pad,
            height: f64::from(bottom - top) + 2. * pad,
        })?;
    }
    Some(source)
}
