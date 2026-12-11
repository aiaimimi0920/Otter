//! D2D pin-interior region crop overlay (inward `rgba(9, 12, 17, 0.56)` dark mask + 8 signal handles)
//! and once-per-gesture four-edge sampled background color cache.
use super::region_box::{compute_box, is_float_inward, to_int_rect, Handle};
use crate::{
    crop_geometry::Rect,
    desktop::{canvas::Canvas, edit_properties::crop::Mode},
    editor_strip::StripFill,
    raster_reframe::{EdgeColors, IntRect},
    raster_strip::Axis,
    raster_strip_sample::sample_edge_color_in_view,
    viewport::{checked_image_bytes, Viewport},
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

pub(in crate::desktop) fn active_reframe(canvas: &Canvas) -> Option<(IntRect, EdgeColors)> {
    if !canvas.crop_mode || canvas.crop_strip.mode != Mode::Rect {
        return None;
    }
    let drag = canvas.crop_drag.as_ref()?;
    let rg = drag.region?;
    if drag.revision != canvas.editor.revision() || !drag.exceeds_threshold() {
        return None;
    }
    let vis = canvas.editor.strip_view()?;
    let image = canvas.image.as_ref()?;
    let (fw, fh) = (vis.frame.width as f32, vis.frame.height as f32);
    let fbox = compute_box((fw, fh), rg, drag.start, drag.end, drag.alt, drag.shift);
    if fbox.2 - fbox.0 < 4.0 || fbox.3 - fbox.1 < 4.0 {
        return None;
    }
    let rect = if is_float_inward(fbox, (fw, fh)) {
        IntRect {
            left: (fbox.0.round() as i32).clamp(0, vis.size.0 as i32),
            top: (fbox.1.round() as i32).clamp(0, vis.size.1 as i32),
            right: (fbox.2.round() as i32).clamp(0, vis.size.0 as i32),
            bottom: (fbox.3.round() as i32).clamp(0, vis.size.1 as i32),
        }
    } else {
        to_int_rect(fbox)
    };
    let (ow, oh) = rect.dimensions()?;
    if ow < 4 || oh < 4 || rect.is_full(vis.size) {
        return None;
    }
    checked_image_bytes(ow, oh)?;
    let colors = match canvas.crop_strip.strip_fill() {
        StripFill::Sampled => {
            let (vw, vh) = vis.size;
            let mut cache = drag.edge_colors.get();
            let mut side = |idx: usize, cond: bool, axis: Axis, split: u32| {
                if !cond {
                    return [0; 4];
                }
                *cache[idx].get_or_insert_with(|| {
                    sample_edge_color_in_view(
                        &image.pixels,
                        (image.width, image.height),
                        vis,
                        axis,
                        split,
                    )
                })
            };
            let c = EdgeColors {
                left: side(
                    0,
                    rect.left < 0 && vw > 0,
                    Axis::Vertical,
                    u32::from(vw > 1),
                ),
                top: side(
                    1,
                    rect.top < 0 && vh > 0,
                    Axis::Horizontal,
                    u32::from(vh > 1),
                ),
                right: side(
                    2,
                    rect.right > vw as i32 && vw > 0,
                    Axis::Vertical,
                    vw.saturating_sub(1),
                ),
                bottom: side(
                    3,
                    rect.bottom > vh as i32 && vh > 0,
                    Axis::Horizontal,
                    vh.saturating_sub(1),
                ),
            };
            drag.edge_colors.set(cache);
            c
        }
        StripFill::Solid(bgra) => EdgeColors::uniform(bgra),
        StripFill::Transparent => EdgeColors::uniform([0; 4]),
    };
    Some((rect, colors))
}

/// Draw D2D excluded-region dark mask `rgba(9, 12, 17, 0.56)`, `#D9FF38` signal border, and 8 control handles.
/// Snaps the 4-part exterior mask to physical device pixels under `ALIASED` mode so no fractional
/// anti-aliasing seam line splits the darkened area outside the crop box at non-100% DPI or zoom.
pub(in crate::desktop) unsafe fn draw_region_overlay(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    vis: Rect,
    viewport: Viewport,
    active_box: (f32, f32, f32, f32),
) {
    let prev = brush.GetColor();
    let (vw, vh) = (vis.width as f32, vis.height as f32);
    let snapped_box = if !is_float_inward(active_box, (vw, vh)) {
        let ir = to_int_rect(active_box);
        (
            ir.left as f32,
            ir.top as f32,
            ir.right as f32,
            ir.bottom as f32,
        )
    } else {
        active_box
    };
    let (mut dpi_x, mut dpi_y) = (96.0f32, 96.0f32);
    target.GetDpi(&mut dpi_x, &mut dpi_y);
    let (fx, fy) = ((dpi_x / 96.0).max(0.25), (dpi_y / 96.0).max(0.25));
    let snap_x = |x: f32| (x * fx).round() / fx;
    let snap_y = |y: f32| (y * fy).round() / fy;
    let to_x = |vx: f32| snap_x(viewport.origin.x + (vis.x as f32 + vx) * viewport.scale);
    let to_y = |vy: f32| snap_y(viewport.origin.y + (vis.y as f32 + vy) * viewport.scale);
    let (vx0, vy0, vx1, vy1) = (to_x(0.0), to_y(0.0), to_x(vw), to_y(vh));
    let (bx0, by0, bx1, by1) = (
        to_x(snapped_box.0),
        to_y(snapped_box.1),
        to_x(snapped_box.2),
        to_y(snapped_box.3),
    );
    let (ix0, iy0) = (bx0.clamp(vx0, vx1), by0.clamp(vy0, vy1));
    let (ix1, iy1) = (bx1.clamp(vx0, vx1), by1.clamp(vy0, vy1));

    let prev_aa = target.GetAntialiasMode();
    target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
    brush.SetColor(&D2D1_COLOR_F {
        r: 9.0 / 255.0,
        g: 12.0 / 255.0,
        b: 17.0 / 255.0,
        a: 0.56,
    });
    for (l, t, r, b) in [
        (vx0, vy0, vx1, iy0),
        (vx0, iy1, vx1, vy1),
        (vx0, iy0, ix0, iy1),
        (ix1, iy0, vx1, iy1),
    ] {
        if r > l && b > t {
            target.FillRectangle(&d2d_rect(l, t, r, b), brush);
        }
    }
    target.SetAntialiasMode(prev_aa);

    let box_rc = d2d_rect(bx0, by0, bx1, by1);
    let obsidian = D2D1_COLOR_F {
        r: 9.0 / 255.0,
        g: 12.0 / 255.0,
        b: 17.0 / 255.0,
        a: 0.92,
    };
    let signal = D2D1_COLOR_F {
        r: 217.0 / 255.0,
        g: 1.0,
        b: 56.0 / 255.0,
        a: 1.0,
    };
    brush.SetColor(&obsidian);
    target.DrawRectangle(&box_rc, brush, 2.5, None);
    brush.SetColor(&signal);
    target.DrawRectangle(&box_rc, brush, 1.5, None);

    for h in Handle::ALL {
        let (hx, hy) = h.position((bx0, by0, bx1, by1));
        let hrc = d2d_rect(hx - 3.5, hy - 3.5, hx + 3.5, hy + 3.5);
        brush.SetColor(&signal);
        target.FillRectangle(&hrc, brush);
        brush.SetColor(&obsidian);
        target.DrawRectangle(&hrc, brush, 1.5, None);
    }
    brush.SetColor(&prev);
}

const fn d2d_rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
