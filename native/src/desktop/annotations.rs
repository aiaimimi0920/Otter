//! Native rendering for basic annotations; the viewport transforms coordinates and the caller owns image clipping.
use super::effect_cache::Cache;
use crate::{
    editor::{Editor, Stroke, Tool},
    viewport::{Point, Viewport},
};
use std::collections::HashSet;
use windows::Win32::Graphics::Direct2D::{Common::*, *};
#[path = "annotation_magnifier.rs"]
pub(super) mod magnifier;
#[path = "annotation_spotlight.rs"]
pub(super) mod spotlight;
use magnifier::Pass;
#[path = "annotation_mosaic_source.rs"]
pub(super) mod sampling;

#[derive(Clone, Copy, Default)]
pub(super) struct Preview<'a> {
    pub offset: Option<(usize, Point)>,
    pub draft: bool,
    pub replacement: Option<(usize, &'a Stroke)>,
    pub group: &'a [(usize, Stroke)],
    pub hidden: Option<usize>,
    pub translation_effects: Option<&'a Editor>,
}
pub(super) struct RasterScene<'a> {
    pub source: Option<crate::mosaic::pixelate::Source<'a>>,
    pub opacity: f32,
    pub allow_blur: bool,
    pub individual_planes: bool,
    pub sharp: &'a mut dyn FnMut(bool) -> windows::core::Result<()>,
    pub border: &'a mut dyn FnMut() -> windows::core::Result<()>,
}

#[cfg(test)]
pub unsafe fn draw_preview(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    preview: Option<(usize, Point)>,
    replacement: Option<(usize, &Stroke)>,
    cache: &mut Cache,
) -> windows::core::Result<()> {
    draw_preview_excluding(
        target,
        brush,
        editor,
        viewport,
        preview,
        replacement,
        None,
        cache,
    )
}

#[cfg(test)]
pub(super) unsafe fn draw_preview_excluding(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    preview: Option<(usize, Point)>,
    replacement: Option<(usize, &Stroke)>,
    hidden: Option<usize>,
    cache: &mut Cache,
) -> windows::core::Result<()> {
    draw_layers(
        target,
        brush,
        editor,
        viewport,
        Preview {
            offset: preview,
            draft: true,
            replacement,
            group: &[],
            hidden,
            translation_effects: None,
        },
        cache,
        Pass::Plain,
    )
}

#[cfg(test)]
pub unsafe fn draw_group_preview(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    group: &[(usize, Stroke)],
    cache: &mut Cache,
) -> windows::core::Result<()> {
    draw_layers(
        target,
        brush,
        editor,
        viewport,
        Preview {
            offset: None,
            draft: true,
            replacement: None,
            group,
            hidden: None,
            translation_effects: None,
        },
        cache,
        Pass::Plain,
    )
}

pub unsafe fn draw_committed(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    cache: &mut Cache,
) -> windows::core::Result<()> {
    draw_layers(
        target,
        brush,
        editor,
        viewport,
        Preview {
            offset: None,
            draft: false,
            replacement: None,
            group: &[],
            hidden: None,
            translation_effects: None,
        },
        cache,
        Pass::Plain,
    )
}

pub(super) unsafe fn draw_layers(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    preview_state: Preview<'_>,
    cache: &mut Cache,
    pass: Pass<'_>,
) -> windows::core::Result<()> {
    draw_scene(
        target,
        brush,
        editor,
        viewport,
        preview_state,
        cache,
        pass,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_scene(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    preview_state: Preview<'_>,
    cache: &mut Cache,
    pass: Pass<'_>,
    mut raster: Option<RasterScene<'_>>,
) -> windows::core::Result<()> {
    let Preview {
        offset: preview,
        draft: include_draft,
        replacement,
        group,
        hidden,
        translation_effects,
    } = preview_state;
    let strokes = || {
        // All group producers build previews in sorted selection order; merge in one pass per rank.
        let mut group = group.iter().peekable();
        editor
            .elements()
            .iter()
            .enumerate()
            .filter(move |(index, _)| {
                Some(*index) != hidden && editor.element_effective_visible(*index)
            })
            .map(move |(index, stroke)| {
                let preview = group
                    .next_if(|(current, _)| *current == index)
                    .map(|(_, preview)| preview);
                let replacement = preview.or_else(|| {
                    replacement
                        .filter(|(selected, _)| *selected == index)
                        .map(|(_, changed)| changed)
                });
                (index, replacement.unwrap_or(stroke), replacement.is_none())
            })
            .chain(
                editor
                    .draft()
                    .filter(|_| include_draft)
                    .map(|stroke| (usize::MAX, stroke, false)),
            )
    };
    let (mut ranks, mut blur, mut mosaic) = (0u8, false, false);
    let mut active_ids = HashSet::new();
    for (_, stroke, _) in strokes() {
        ranks |= 1 << stroke.tool.render_rank();
        blur |= stroke.tool == Tool::Blur;
        mosaic |= stroke.tool == Tool::Mosaic;
    }
    // Previews retain official IDs but must not replace committed geometry caches; committed entries also survive hiding/transforms.
    active_ids.extend(editor.elements().iter().map(Stroke::annotation_id));
    let spot_editor = translation_effects.unwrap_or(editor);
    let spot_blur = spot_editor
        .has_spotlight()
        .then(|| spot_editor.spotlight_blur_image())
        .flatten();
    let translated_blur = |index: usize| translation_effects?.elements().get(index)?.blur.as_ref();
    let spot_strokes = || {
        strokes()
            .filter(|(_, s, _)| s.tool.spotlight())
            .map(|(index, stroke, _)| {
                let mut vp = viewport;
                if let Some((_, offset)) = preview.filter(|(i, _)| *i == index) {
                    vp.origin.x += offset.x * vp.scale;
                    vp.origin.y += offset.y * vp.scale;
                }
                (stroke, vp, viewport)
            })
    };
    // After undoing/deleting the last effect, release its cache on the next frame rather than waiting for window destruction.
    cache.retain_tools(blur || spot_blur.is_some(), mosaic);
    if blur || spot_blur.is_some() {
        cache.retain_blurs(
            strokes()
                .filter_map(|(index, stroke, _)| translated_blur(index).or(stroke.blur.as_ref()))
                .chain(spot_blur),
        );
    }
    cache.annotations.retain_active(&active_ids);
    if let Some((plane_scene, order)) = raster
        .as_mut()
        .filter(|r| r.individual_planes && translation_effects.is_none())
        .and_then(|r| editor.scene_paint_order().map(|o| (r, o)))
    {
        scene::draw(
            target,
            brush,
            editor,
            viewport,
            preview_state,
            cache,
            pass,
            &order,
            plane_scene.opacity,
        )?;
        return (plane_scene.border)();
    }
    cache.planes.clear();
    let source = sampling::prepare(editor, &mut raster, strokes(), preview_state, mosaic);
    let scene_owns_raster = raster.is_some();
    if let Some(raster) = raster {
        if let Some(image) = spot_blur.filter(|_| raster.allow_blur) {
            spotlight::draw_raster(
                target,
                image,
                viewport,
                cache,
                spot_strokes(),
                raster.opacity,
                || (raster.sharp)(false),
            )?;
            (raster.border)()?;
        } else {
            (raster.sharp)(true)?;
        }
    }
    // Baseline highlighters all sit below other annotations; overpainting within the layer never exceeds the overall 35% cap.
    for rank in 0..=5 {
        if pass.lower() && rank > 2 {
            break;
        }
        if ranks & (1 << rank) == 0 {
            continue;
        }
        if rank == 3 {
            spotlight::draw(
                target,
                brush,
                editor.spotlight_percent(),
                if scene_owns_raster { None } else { spot_blur },
                viewport,
                cache,
                spot_strokes(),
            )?;
            continue;
        }
        let _wash = if rank == 0 {
            let (left, top, right, bottom) =
                super::annotation_rotation::visible_bounds(target, 0.0)?;
            let clip = crate::highlighter_bounds::Bounds {
                left,
                top,
                right,
                bottom,
            };
            let Some(bounds) = crate::highlighter_bounds::visible(
                strokes().map(|(index, stroke, _)| (index, stroke)),
                viewport,
                preview,
                clip,
            ) else {
                continue;
            };
            Some(super::annotation_opacity::push_wash(target, bounds))
        } else {
            None
        };
        for (index, stroke, cacheable) in strokes() {
            if stroke.tool.render_rank() != rank {
                continue;
            }
            let mut position = viewport;
            if let Some((selected, offset)) = preview {
                if selected == index {
                    position.origin.x += offset.x * position.scale;
                    position.origin.y += offset.y * position.scale;
                }
            }
            let _clip = stroke.visual_clip().map(|clip| {
                super::render_frame::Clip::push(target, &visual_clip_rect(clip, position))
            });
            if rank == 4 {
                magnifier::draw(target, pass, stroke, position)?;
            } else if let Some(texture) =
                translated_blur(index).filter(|_| stroke.tool == Tool::Blur)
            {
                let _rotation = super::annotation_rotation::apply(target, stroke, position);
                super::annotation_blur::draw_with_image(target, stroke, position, cache, texture)?;
            } else {
                draw_stroke(
                    target,
                    brush,
                    stroke,
                    position,
                    cacheable,
                    cache,
                    source.as_ref(),
                )?;
            }
        }
    }
    Ok(())
}

fn visual_clip_rect(clip: crate::crop_geometry::Rect, viewport: Viewport) -> D2D_RECT_F {
    D2D_RECT_F {
        left: viewport.origin.x + clip.x as f32 * viewport.scale,
        top: viewport.origin.y + clip.y as f32 * viewport.scale,
        right: viewport.origin.x + (clip.x + clip.width) as f32 * viewport.scale,
        bottom: viewport.origin.y + (clip.y + clip.height) as f32 * viewport.scale,
    }
}

unsafe fn draw_stroke(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &Stroke,
    viewport: Viewport,
    cacheable: bool,
    cache: &mut Cache,
    source: Option<&crate::mosaic::pixelate::Source<'_>>,
) -> windows::core::Result<()> {
    if !stroke.visible_paint() || stroke.points.is_empty() {
        return Ok(());
    }
    let _rotation = super::annotation_rotation::apply(target, stroke, viewport);
    if stroke.tool == Tool::Blur {
        return super::annotation_blur::draw(target, stroke, viewport, cache);
    }
    // Obscuring tools do not inherit ordinary brush opacity/dashes, preventing shared styles from accidentally exposing the base image.
    if matches!(stroke.tool, Tool::MagicEraser | Tool::Simplify) {
        return super::annotation_inpaint::draw(target, stroke, viewport);
    }
    if stroke.tool == Tool::Mosaic {
        if let Some(color) = stroke.solid_mask {
            return solid::draw(target, stroke, viewport, color);
        }
        return super::annotation_mosaic::draw(target, stroke, viewport, &mut cache.mosaic, source);
    }
    if stroke.tool == Tool::Paintbrush {
        return super::annotation_paintbrush::draw_cached(
            target,
            brush,
            stroke,
            viewport,
            cacheable,
            &mut cache.annotations,
        );
    }
    let layer = super::annotation_opacity::push(target, stroke, viewport)?;
    let result = draw_opaque_stroke(
        target,
        brush,
        stroke,
        viewport,
        cacheable,
        &mut cache.annotations,
    );
    // Restore the layer stack before propagating errors, including geometry-creation failures.
    drop(layer);
    result
}

#[path = "pin_layer_scene_paint.rs"]
pub(super) mod scene;
#[path = "annotation_solid.rs"]
mod solid;

unsafe fn draw_opaque_stroke(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &Stroke,
    viewport: Viewport,
    cacheable: bool,
    cache: &mut super::effect_cache::annotation_cache::Cache,
) -> windows::core::Result<()> {
    let Some(first) = stroke.points.first() else {
        return Ok(());
    };
    let a = transform(*first, viewport);
    let b = transform(*stroke.points.last().unwrap(), viewport);
    let width = stroke.width * viewport.scale;
    let dash = super::annotation_dash::cached(target, stroke, cache)?;
    let crate::stroke_style::Color(red, green, blue) = stroke.color;
    brush.SetColor(&D2D1_COLOR_F {
        r: red as f32 / 255.0,
        g: green as f32 / 255.0,
        b: blue as f32 / 255.0,
        a: super::annotation_opacity::stroke_alpha(stroke),
    });
    let rect = D2D_RECT_F {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    };
    match stroke.tool {
        Tool::SpotRect | Tool::SpotRounded | Tool::SpotEllipse | Tool::Magnifier => {
            unreachable!("document effects use staged composition")
        }
        Tool::Mosaic | Tool::Blur | Tool::MagicEraser | Tool::Simplify => {
            unreachable!("effects are drawn before ordinary opacity")
        }
        Tool::Serial => super::annotation_serial::draw(target, brush, stroke, viewport)?,
        Tool::Text => {
            super::annotation_text::draw_cached(target, brush, stroke, viewport, cacheable, cache)?
        }
        Tool::Brush | Tool::Highlighter | Tool::Polyline => {
            super::annotation_freehand::draw_cached(
                target,
                brush,
                stroke,
                viewport,
                dash.as_ref(),
                cacheable,
                cache,
            )?;
        }
        Tool::Line | Tool::Arrow => {
            super::annotation_linear::draw(target, brush, stroke, viewport, dash.as_ref())?;
        }
        Tool::Bezier => {
            super::annotation_bezier::draw_cached(
                target,
                brush,
                stroke,
                viewport,
                width,
                dash.as_ref(),
                cacheable,
                cache,
            )?;
        }
        Tool::Rectangle | Tool::RoundedRectangle | Tool::Ellipse => super::annotation_shapes::draw(
            target,
            brush,
            stroke,
            rect,
            viewport.scale,
            dash.as_ref(),
        ),
        Tool::Pan | Tool::Select | Tool::Paintbrush | Tool::Eraser => {}
        Tool::Triangle | Tool::Polygon => super::annotation_polygons::draw_cached(
            target,
            brush,
            stroke,
            viewport,
            dash.as_ref(),
            cacheable,
            cache,
        )?,
    }
    Ok(())
}

fn transform(point: Point, viewport: Viewport) -> D2D_POINT_2F {
    D2D_POINT_2F {
        x: viewport.origin.x + point.x * viewport.scale,
        y: viewport.origin.y + point.y * viewport.scale,
    }
}
