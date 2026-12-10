//! Build positively wound, rotation-preserving holes, then exclude their union
//! from the visible target once. Overlapping lights never darken each other.
use super::*;
use windows::core::{Interface, Result};

pub(in crate::desktop) unsafe fn hole(
    f: &ID2D1Factory,
    tool: Tool,
    r: D2D_RECT_F,
    radius: f32,
) -> Result<ID2D1Geometry> {
    match tool {
        Tool::SpotRect => f.CreateRectangleGeometry(&r)?.cast(),
        Tool::SpotRounded => {
            let radius = radius
                .min((r.right - r.left) * 0.5)
                .min((r.bottom - r.top) * 0.5);
            f.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            })?
            .cast()
        }
        Tool::SpotEllipse => f
            .CreateEllipseGeometry(&D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: (r.left + r.right) * 0.5,
                    y: (r.top + r.bottom) * 0.5,
                },
                radiusX: (r.right - r.left) * 0.5,
                radiusY: (r.bottom - r.top) * 0.5,
            })?
            .cast(),
        _ => unreachable!("not a spotlight"),
    }
}
unsafe fn masks<'a>(
    target: &ID2D1RenderTarget,
    strokes: impl Iterator<Item = (&'a Stroke, Viewport, Viewport)>,
) -> Result<Option<(D2D_RECT_F, ID2D1Geometry, ID2D1PathGeometry)>> {
    let f = target.GetFactory()?;
    let mut holes = Vec::new();
    let mut domains = Vec::new();
    let mut unbounded = false;
    for (s, v, domain_vp) in strokes {
        let [a, b] = s.points.as_slice() else {
            continue;
        };
        let (a, b) = (transform(*a, v), transform(*b, v));
        if a.x == b.x || a.y == b.y {
            continue;
        }
        let r = D2D_RECT_F {
            left: a.x.min(b.x),
            right: a.x.max(b.x),
            top: a.y.min(b.y),
            bottom: a.y.max(b.y),
        };
        let geometry = hole(&f, s.tool, r, s.corner_radius * v.scale)?;
        let geometry = if s.rotation != 0. {
            let (sin, cos) = s.rotation.to_radians().sin_cos();
            let (x, y) = ((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
            let mut m = D2D1_LAYER_PARAMETERS::default().maskTransform;
            m.M11 = cos;
            m.M12 = sin;
            m.M21 = -sin;
            m.M22 = cos;
            m.M31 = x - x * cos + y * sin;
            m.M32 = y - x * sin - y * cos;
            f.CreateTransformedGeometry(&geometry, &m)?.cast()?
        } else {
            geometry
        };
        let geometry = if let Some(domain) = s.visual_clip() {
            let clip = f.CreateRectangleGeometry(&visual_clip_rect(domain, domain_vp))?;
            let clipped = combine(&f, &geometry, &clip.cast()?, D2D1_COMBINE_MODE_INTERSECT)?;
            domains.push(Some(clip.cast()?));
            clipped.cast()?
        } else {
            unbounded = true;
            geometry
        };
        holes.push(Some(geometry));
    }
    if holes.is_empty() {
        return Ok(None);
    }
    let group = f.CreateGeometryGroup(D2D1_FILL_MODE_WINDING, &holes)?;
    let (left, top, right, bottom) = super::super::annotation_rotation::visible_bounds(target, 0.)?;
    let outer_rect = D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    };
    let outer: ID2D1Geometry = f.CreateRectangleGeometry(&outer_rect)?.cast()?;
    let holes: ID2D1Geometry = group.cast()?;
    if unbounded {
        let dark = combine(&f, &outer, &holes, D2D1_COMBINE_MODE_EXCLUDE)?;
        return Ok(Some((outer_rect, holes, dark)));
    }
    let domains: ID2D1Geometry = f
        .CreateGeometryGroup(D2D1_FILL_MODE_WINDING, &domains)?
        .cast()?;
    let visible = combine(&f, &outer, &domains, D2D1_COMBINE_MODE_INTERSECT)?;
    let dark = combine(&f, &visible.cast()?, &holes, D2D1_COMBINE_MODE_EXCLUDE)?;
    let sharp = combine(&f, &outer, &dark.cast()?, D2D1_COMBINE_MODE_EXCLUDE)?;
    Ok(Some((outer_rect, sharp.cast()?, dark)))
}

unsafe fn combine(
    f: &ID2D1Factory,
    a: &ID2D1Geometry,
    b: &ID2D1Geometry,
    mode: D2D1_COMBINE_MODE,
) -> Result<ID2D1PathGeometry> {
    let mask = f.CreatePathGeometry()?;
    let sink = mask.Open()?;
    a.CombineWithGeometry(b, mode, None, 0.25, &sink)?;
    sink.Close()?;
    Ok(mask)
}

pub(super) unsafe fn draw_raster<'a>(
    target: &ID2D1RenderTarget,
    image: &crate::blur_image::BlurImage,
    viewport: Viewport,
    cache: &mut Cache,
    strokes: impl Iterator<Item = (&'a Stroke, Viewport, Viewport)>,
    opacity: f32,
    sharp: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let Some((bounds, holes, outside)) = masks(target, strokes)? else {
        return sharp();
    };
    // Disjoint pixel ownership prevents double alpha and sharp detail leaking
    // through blurred semitransparent pixels. Two source-over AA masks would
    // leave a seam where both receive fractional coverage.
    {
        let _layer = super::super::annotation_opacity::push_mask_mode(
            target,
            bounds,
            holes,
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        sharp()?;
    }
    draw_blur(
        target,
        image,
        viewport,
        bounds,
        outside.cast()?,
        cache,
        opacity,
        D2D1_ANTIALIAS_MODE_ALIASED,
    )
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_blur(
    target: &ID2D1RenderTarget,
    image: &crate::blur_image::BlurImage,
    viewport: Viewport,
    bounds: D2D_RECT_F,
    mask: ID2D1Geometry,
    cache: &mut Cache,
    opacity: f32,
    mode: D2D1_ANTIALIAS_MODE,
) -> Result<()> {
    let _layer =
        super::super::annotation_opacity::push_mask_mode(target, bounds, mask.clone(), mode);
    if image.width() > 2048 || image.height() > 2048 {
        super::super::annotation_blur::tiles_draw(
            target, image, viewport, bounds, &mask, cache, opacity,
        )?;
    } else {
        let bitmap = cache.blur(target, image)?;
        let frame = image.frame();
        target.DrawBitmap(
            &bitmap,
            Some(&D2D_RECT_F {
                left: viewport.origin.x + frame.x as f32 * viewport.scale,
                top: viewport.origin.y + frame.y as f32 * viewport.scale,
                right: viewport.origin.x + (frame.x + frame.width) as f32 * viewport.scale,
                bottom: viewport.origin.y + (frame.y + frame.height) as f32 * viewport.scale,
            }),
            opacity,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
    Ok(())
}

pub(super) unsafe fn draw<'a>(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    percent: u8,
    blur_image: Option<&crate::blur_image::BlurImage>,
    viewport: Viewport,
    cache: &mut Cache,
    strokes: impl Iterator<Item = (&'a Stroke, Viewport, Viewport)>,
) -> Result<()> {
    if percent == 0 && blur_image.is_none() {
        return Ok(());
    }
    let Some((bounds, _, mask)) = masks(target, strokes)? else {
        return Ok(());
    };
    if let Some(image) = blur_image {
        draw_blur(
            target,
            image,
            viewport,
            bounds,
            mask.cast()?,
            cache,
            1.0,
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        )?;
    }
    if percent > 0 {
        brush.SetColor(&D2D1_COLOR_F {
            a: f32::from(percent) / 100.,
            ..Default::default()
        });
        target.FillGeometry(&mask, brush, None);
    }
    Ok(())
}
