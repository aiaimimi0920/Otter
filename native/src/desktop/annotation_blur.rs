//! Draw precomputed blur snapshots; masks and white overlays share a layer, with no convolution in paint callbacks.
use crate::{editor::Stroke, viewport::Viewport};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::E_INVALIDARG,
        Graphics::Direct2D::{Common::*, *},
    },
};
#[path = "annotation_blur_geometry.rs"]
mod geometry;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "blur_local_tile_tests.rs"]
mod local_tile_tests;
#[path = "annotation_blur_tiles.rs"]
mod tiles;
pub(in crate::desktop) use tiles::draw as tiles_draw;
pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    stroke: &Stroke,
    viewport: Viewport,
    cache: &mut super::effect_cache::Cache,
) -> Result<()> {
    draw_impl(target, stroke, viewport, cache, None)
}

// Tests may force whole-image drawing with the same mask/clip as a reference; production still tiles automatically by texture size.
unsafe fn draw_impl(
    target: &ID2D1RenderTarget,
    stroke: &Stroke,
    viewport: Viewport,
    cache: &mut super::effect_cache::Cache,
    tiled: Option<bool>,
) -> Result<()> {
    let image = stroke
        .blur
        .as_ref()
        .ok_or_else(|| Error::new(E_INVALIDARG, "Blur image missing"))?;
    draw_sample(target, stroke, viewport, cache, image, tiled)
}

pub(super) unsafe fn draw_with_image(
    target: &ID2D1RenderTarget,
    stroke: &Stroke,
    viewport: Viewport,
    cache: &mut super::effect_cache::Cache,
    image: &crate::blur_image::BlurImage,
) -> Result<()> {
    draw_sample(target, stroke, viewport, cache, image, None)
}

unsafe fn draw_sample(
    target: &ID2D1RenderTarget,
    stroke: &Stroke,
    viewport: Viewport,
    cache: &mut super::effect_cache::Cache,
    image: &crate::blur_image::BlurImage,
    tiled: Option<bool>,
) -> Result<()> {
    let mask = geometry::mask(target, stroke, viewport, image)?;
    let mut bounds = mask.GetBounds(None)?;
    let visible = super::annotation_rotation::visible_bounds(target, 0.0)?;
    bounds.left = bounds.left.max(visible.0);
    bounds.top = bounds.top.max(visible.1);
    bounds.right = bounds.right.min(visible.2);
    bounds.bottom = bounds.bottom.min(visible.3);
    if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
        return Ok(());
    }
    let _layer = super::annotation_opacity::push_mask(target, bounds, mask.clone());
    let _effect_clip = image
        .effect_clip()
        .map(|_| clip(target, image.frame(), viewport))
        .transpose()?;
    {
        let _source_clip = image
            .effect_clip()
            .map(|rect| clip(target, rect, viewport))
            .transpose()?;
        if tiled.unwrap_or(image.width() > 2048 || image.height() > 2048) {
            tiles::draw(target, image, viewport, bounds, &mask, cache, 1.0)?;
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
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
    let bounds = geometry::wash_bounds(image, viewport, bounds);
    if bounds.right > bounds.left && bounds.bottom > bounds.top {
        let wash = target.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.08,
            },
            None,
        )?;
        target.FillRectangle(&bounds, &wash);
    }
    Ok(())
}

unsafe fn clip(
    target: &ID2D1RenderTarget,
    rect: crate::crop_geometry::Rect,
    viewport: Viewport,
) -> Result<super::annotation_opacity::Layer<'_>> {
    use windows::core::Interface;
    let bounds = D2D_RECT_F {
        left: viewport.origin.x + rect.x as f32 * viewport.scale,
        top: viewport.origin.y + rect.y as f32 * viewport.scale,
        right: viewport.origin.x + (rect.x + rect.width) as f32 * viewport.scale,
        bottom: viewport.origin.y + (rect.y + rect.height) as f32 * viewport.scale,
    };
    // AxisAlignedClip expands rotated rectangles to axis-aligned bounds and cannot serve as a local Canvas clip.
    let mask = target
        .GetFactory()?
        .CreateRectangleGeometry(&bounds)?
        .cast()?;
    Ok(super::annotation_opacity::push_mask(target, bounds, mask))
}
