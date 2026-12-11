//! D2D canvas overlay rendering and live preview specification for Rect, StripCut, and StripInsert drags.
use super::expand_paint::active_reframe;
use super::region_box::{compute_box, RegionGesture};
use super::{effective_mode, Drag};
use crate::{
    crop_geometry::Rect,
    desktop::{canvas::Canvas, edit_properties::crop::Mode},
    editor_strip::StripFill,
    raster_strip::{clamp_cut_range, clamp_insert_range, Axis, PreviewOp, SubRect},
    raster_strip_sample::{sample_edge_color_in_view, StripView},
    viewport::{checked_image_bytes, Viewport},
};
use std::cell::RefCell;
use windows::{
    core::Interface,
    Win32::Graphics::Direct2D::{Common::*, *},
};

thread_local! {
    static DASH_CACHE: RefCell<Option<(usize, ID2D1StrokeStyle)>> = const { RefCell::new(None) };
}

unsafe fn cached_dash_style(target: &ID2D1RenderTarget) -> Option<ID2D1StrokeStyle> {
    let factory = target.GetFactory().ok()?;
    let key = factory.as_raw() as usize;
    DASH_CACHE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some((cached_key, style)) = guard.as_ref() {
            if *cached_key == key {
                return Some(style.clone());
            }
        }
        let style = factory
            .CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    dashStyle: D2D1_DASH_STYLE_DASH,
                    ..Default::default()
                },
                None,
            )
            .ok()?;
        *guard = Some((key, style.clone()));
        Some(style)
    })
}

pub(super) fn preview_spec(canvas: &Canvas) -> Option<(StripView, PreviewOp, (u32, u32))> {
    if !canvas.crop_mode {
        return None;
    }
    let drag = canvas.crop_drag.as_ref()?;
    if drag.revision != canvas.editor.revision() || !drag.exceeds_threshold() {
        return None;
    }
    let vis = canvas.editor.strip_view()?;
    let image = canvas.image.as_ref()?;
    if canvas.crop_strip.mode == Mode::Rect {
        let (rect, colors) = active_reframe(canvas)?;
        let res = rect.dimensions()?;
        let op = if rect.is_pure_inward(vis.size) {
            PreviewOp::Rect(SubRect {
                x: rect.left as u32,
                y: rect.top as u32,
                width: res.0,
                height: res.1,
            })
        } else {
            PreviewOp::Reframe { rect, colors }
        };
        return Some((vis, op, res));
    }
    let mode = effective_mode(canvas.crop_strip.mode, drag.alt);

    let axis = drag.axis();
    let (a0, a1, len) = match axis {
        Axis::Horizontal => (
            drag.start.y - vis.frame.y as f32,
            drag.end.y - vis.frame.y as f32,
            vis.size.1,
        ),
        Axis::Vertical => (
            drag.start.x - vis.frame.x as f32,
            drag.end.x - vis.frame.x as f32,
            vis.size.0,
        ),
    };
    let to_u32 = |v: f32| v.round().clamp(0.0, len as f32) as u32;
    if mode == Mode::StripCut {
        let Some((start, end)) = clamp_cut_range(len, to_u32(a0), to_u32(a1)) else {
            return Some(intact_preview(vis));
        };
        let res = axis_size(vis, axis, len - (end - start));
        let op = PreviewOp::Cut {
            axis,
            start,
            end,
            seam_hint: canvas.crop_strip.seam_hint,
        };
        return Some((vis, op, res));
    }

    let Some((split, delta)) = clamp_insert_range(len, to_u32(a0), (a1 - a0).abs().round() as u32)
    else {
        return Some(intact_preview(vis));
    };
    let fill = match canvas.crop_strip.strip_fill() {
        StripFill::Sampled => {
            let index = usize::from(axis == Axis::Vertical);
            let mut cache = drag.sampled.get();
            if cache[index].is_none_or(|(key, _)| key != split) {
                cache[index] = Some((
                    split,
                    sample_edge_color_in_view(
                        &image.pixels,
                        (image.width, image.height),
                        vis,
                        axis,
                        split,
                    ),
                ));
                drag.sampled.set(cache);
            }
            cache[index].unwrap().1
        }
        StripFill::Solid(bgra) => bgra,
        StripFill::Transparent => [0, 0, 0, 0],
    };
    let res = axis_size(vis, axis, len + delta);
    checked_image_bytes(res.0, res.1)?;
    let op = PreviewOp::Insert {
        axis,
        split,
        delta,
        fill,
    };
    Some((vis, op, res))
}

/// One protected scene per revision-guarded gesture, including a cached failure to avoid hot-path retry storms.
pub(in crate::desktop) unsafe fn preview_source(
    canvas: &Canvas,
    vis: StripView,
) -> Option<(StripView, super::super::image::Image)> {
    if canvas.editor.elements().is_empty() && canvas.editor.layers()?.annotations.is_none() {
        return Some((vis, canvas.image.as_ref()?.clone()));
    }
    let drag = canvas.crop_drag.as_ref()?;
    let mut cached = drag.thumbnail.borrow_mut();
    if cached.is_none() {
        let result = super::thumbnail(canvas);
        if let Err(error) = &result {
            eprintln!("native-crop-preview: {error}");
        }
        *cached = Some(result);
    }
    let thumb = cached.as_ref()?.as_ref().ok()?.clone();
    let source = Rect {
        x: 0.0,
        y: 0.0,
        width: thumb.width as f64,
        height: thumb.height as f64,
    };
    let target = canvas.editor.strip_view()?.frame;
    let vis = StripView::new(
        vis.frame,
        (thumb.width, thumb.height),
        Some(crate::image_projection::Projection { source, target }),
    )?;
    Some((vis, thumb))
}

pub(in crate::desktop) unsafe fn draw(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    crop_mode: bool,
    drag: Option<&Drag>,
    mode: Mode,
    visible: Option<Rect>,
    viewport: Viewport,
) {
    if crop_mode && mode == Mode::Rect {
        if let Some(vis) = visible {
            let (vw, vh) = (vis.width as f32, vis.height as f32);
            let active = match drag.and_then(|d| d.region.map(|rg| (d, rg))) {
                Some((d, rg)) if rg != RegionGesture::Marquee || d.exceeds_threshold() => {
                    compute_box((vw, vh), rg, d.start, d.end, d.alt, d.shift)
                }
                _ => (0.0, 0.0, vw, vh),
            };
            super::expand_paint::draw_region_overlay(target, brush, vis, viewport, active);
        }
        return;
    }
    let Some(drag) = drag else {
        return;
    };
    let effective = effective_mode(mode, drag.alt);
    let previous = brush.GetColor();
    let to_x = |x: f32| viewport.origin.x + x * viewport.scale;
    let to_y = |y: f32| viewport.origin.y + y * viewport.scale;
    if !drag.exceeds_threshold() {
        return;
    }
    let Some(vis) = visible else {
        return;
    };
    let axis = drag.axis();
    let dash_style = cached_dash_style(target);
    let (vx0, vy0) = (to_x(vis.x as f32), to_y(vis.y as f32));
    let (vx1, vy1) = (
        to_x((vis.x + vis.width) as f32),
        to_y((vis.y + vis.height) as f32),
    );
    let (band, line_a, line_b) = match axis {
        Axis::Horizontal => {
            let (sy, ey) = (to_y(drag.start.y), to_y(drag.end.y));
            (
                d2d_rect(vx0, sy.min(ey), vx1, sy.max(ey)),
                (pt(vx0, sy), pt(vx1, sy)),
                (pt(vx0, ey), pt(vx1, ey)),
            )
        }
        Axis::Vertical => {
            let (sx, ex) = (to_x(drag.start.x), to_x(drag.end.x));
            (
                d2d_rect(sx.min(ex), vy0, sx.max(ex), vy1),
                (pt(sx, vy0), pt(sx, vy1)),
                (pt(ex, vy0), pt(ex, vy1)),
            )
        }
    };
    let (r, g, b, fa, la) = if effective == Mode::StripCut {
        (248.0 / 255.0, 113.0 / 255.0, 113.0 / 255.0, 0.20, 0.92)
    } else {
        (217.0 / 255.0, 1.0, 56.0 / 255.0, 0.16, 0.92)
    };
    brush.SetColor(&rgba(r, g, b, fa));
    target.FillRectangle(&band, brush);
    brush.SetColor(&rgba(r, g, b, la));
    target.DrawLine(line_a.0, line_a.1, brush, 1.5, dash_style.as_ref());
    if effective == Mode::StripCut {
        target.DrawLine(line_b.0, line_b.1, brush, 1.5, dash_style.as_ref());
    }
    brush.SetColor(&previous);
}

fn intact_preview(vis: StripView) -> (StripView, PreviewOp, (u32, u32)) {
    let (w, h) = vis.size;
    let sub = SubRect {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    (vis, PreviewOp::Rect(sub), (w, h))
}

fn axis_size(vis: StripView, axis: Axis, len: u32) -> (u32, u32) {
    if axis == Axis::Horizontal {
        (vis.size.0, len)
    } else {
        (len, vis.size.1)
    }
}

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

const fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

const fn d2d_rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
