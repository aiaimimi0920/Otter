//! Explicit density composition: resample only the base, then replay vectors at output density.
use super::*;
use crate::{
    crop_geometry::Rect,
    image_projection::{Projection, Sampling},
};
use otter_core::export_zoom_policy::{ExportScaleMode, PinZoomSnapshot};
use std::sync::atomic::{AtomicBool, Ordering};
#[path = "export_zoom_resample.rs"]
mod resample;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "export_zoom_render_tests.rs"]
mod tests;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct Request {
    pub snapshot: PinZoomSnapshot,
    pub bake_grid: bool,
}
fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(windows::Win32::Foundation::E_ABORT.into())
    } else {
        Ok(())
    }
}
fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x as f32,
        top: r.y as f32,
        right: (r.x + r.width) as f32,
        bottom: (r.y + r.height) as f32,
    }
}
pub(in crate::desktop) fn compose(
    image: &Image,
    editor: &Editor,
    style: &style::Snapshot,
    wic: &IWICImagingFactory,
    opacity: f32,
    request: Request,
    stop: &AtomicBool,
) -> Result<ComposedImage> {
    check(stop)?;
    if editor.draft().is_some() {
        return Err(Error::new(
            E_INVALIDARG,
            "Scaled export requires committed edits",
        ));
    }
    let output = request
        .snapshot
        .output(ExportScaleMode::CurrentPinZoom)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Scaled export exceeds 8192px/32MP budget"))?;
    let current = editor.layers().map(|l| Image {
        width: l.size.0,
        height: l.size.1,
        pixels: l.base.clone(),
    });
    let image = style
        .translation
        .as_ref()
        .map_or_else(|| current.as_ref().unwrap_or(image), |t| &t.0.base);
    let visible = editor.annotation_frame().unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: image.width as f64,
        height: image.height as f64,
    });
    let sampling = editor
        .raster_base_projection()
        .map(|p| {
            Projection::clipped(p.source, p.target, (image.width, image.height))
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid scaled base projection"))
        })
        .transpose()?
        .unwrap_or_default();
    let base = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: image.width as f32,
        bottom: image.height as f32,
    };
    let mut layout = source_resolution::Layout {
        output,
        visible,
        base,
        base_clip: None,
        sampling,
        interpolation: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        border: None,
        radius: 0.0,
        pixel_view: request.snapshot.pixel_view,
    };
    layout.pixel_view.show_grid &= request.bake_grid;
    let zoom = match sampling {
        Sampling::Region(p) => p.target.width / p.source.width * output.0 as f64 / visible.width,
        _ => output.0 as f64 / visible.width,
    } as f32;
    let geometry = source_resolution::Frame::for_zoom(&layout);
    use source_resolution::source_blur;
    let prepared = if let Some(translation) = &style.translation {
        source_blur::prepare_translation(translation, editor, Some(&geometry), stop)?
    } else {
        let local = source_blur::prepare_active(image, editor, &geometry, stop)?;
        Some(source_blur::attach_spotlight(
            image, editor, &geometry, local, stop,
        )?)
    };
    let scaled = if !request.snapshot.pixel_view.use_nearest_neighbor(zoom) {
        layout.pixel_view.show_grid = false;
        resample::visible(wic, image, &mut layout, stop)?
    } else {
        None
    };
    check(stop)?;
    let result = compose_frame(
        scaled.as_ref().unwrap_or(image),
        prepared.as_ref().unwrap_or(editor),
        wic,
        opacity,
        crate::pixels::reserve,
        Some(&layout),
        Some(style),
    )?;
    check(stop)?;
    Ok(result)
}
pub(super) unsafe fn grid(
    target: &ID2D1RenderTarget,
    bitmap: &ID2D1Bitmap,
    layout: &source_resolution::Layout,
) -> Result<()> {
    let size = bitmap.GetPixelSize();
    let (source, dest) = match layout.sampling {
        Sampling::Empty => return Ok(()),
        Sampling::Region(p) => (rect(p.source), rect(p.target)),
        Sampling::Full => (
            D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: size.width as f32,
                bottom: size.height as f32,
            },
            layout.base,
        ),
    };
    let geometry = crate::desktop::pin_pixel_grid_paint::Geometry::new(
        target,
        dest,
        source,
        (size.width, size.height),
    );
    crate::desktop::pin_pixel_grid_paint::draw_grid(target, geometry, layout.pixel_view)
}
