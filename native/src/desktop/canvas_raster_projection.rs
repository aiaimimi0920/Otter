//! D2D receives only bounded source/target rectangles clipped to texture boundaries; empty regions never fall back to the whole image.
use super::*;

pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    bitmap: &Bitmap,
    fallback: &D2D_RECT_F,
    mapping: Option<crate::image_projection::Projection>,
    viewport: Viewport,
    view: otter_core::pin_pixel_view::PixelViewConfig,
) -> Result<Option<crate::desktop::pin_pixel_grid_paint::Geometry>> {
    use crate::image_projection::{Projection, Sampling};
    let Some(mapping) = mapping else {
        let source = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: bitmap.size.0 as f32,
            bottom: bitmap.size.1 as f32,
        };
        let geometry = super::super::super::pin_pixel_grid_paint::Geometry::new(
            target,
            *fallback,
            source,
            bitmap.size,
        );
        target.DrawBitmap(
            &bitmap.bitmap,
            Some(fallback),
            1.0,
            interpolation(view, geometry.step.0),
            None,
        );
        super::super::super::pin_pixel_grid_paint::draw_grid(target, geometry, view)?;
        return Ok(Some(geometry));
    };
    let Some(Sampling::Region(mapping)) =
        Projection::clipped(mapping.source, mapping.target, bitmap.size)
    else {
        return Ok(None);
    };
    let source = rect(mapping.source);
    let r = mapping.target;
    let destination = rect(crate::crop_geometry::Rect {
        x: viewport.origin.x as f64 + r.x * viewport.scale as f64,
        y: viewport.origin.y as f64 + r.y * viewport.scale as f64,
        width: r.width * viewport.scale as f64,
        height: r.height * viewport.scale as f64,
    });
    let geometry = super::super::super::pin_pixel_grid_paint::Geometry::new(
        target,
        destination,
        source,
        bitmap.size,
    );
    target.DrawBitmap(
        &bitmap.bitmap,
        Some(&destination),
        1.0,
        interpolation(view, geometry.step.0),
        Some(&source),
    );
    super::super::super::pin_pixel_grid_paint::draw_grid(target, geometry, view)?;
    Ok(Some(geometry))
}
fn interpolation(
    view: otter_core::pin_pixel_view::PixelViewConfig,
    zoom: f32,
) -> D2D1_BITMAP_INTERPOLATION_MODE {
    if view.use_nearest_neighbor(zoom) {
        D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
    } else {
        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
    }
}
fn rect(r: crate::crop_geometry::Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x as f32,
        top: r.y as f32,
        right: (r.x + r.width) as f32,
        bottom: (r.y + r.height) as f32,
    }
}
