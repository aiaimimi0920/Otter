//! Direct2D rendering for committed Magic Eraser / UI Simplify PBGRA patches
//! and transient `#D9FF38` selection/brush preview drafts (never exported).
use crate::{
    editor::Stroke,
    viewport::{Point, Viewport},
};
use windows::{
    core::Result,
    Win32::Graphics::Direct2D::{Common::*, *},
};

const ACCENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0xD9 as f32 / 255.0,
    g: 0xFF as f32 / 255.0,
    b: 0x38 as f32 / 255.0,
    a: 0.92,
};

pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    stroke: &Stroke,
    viewport: Viewport,
) -> Result<()> {
    let Some(layer) = stroke.inpaint.as_ref() else {
        return Ok(());
    };
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    for patch in &layer.patches {
        let size = D2D_SIZE_U {
            width: patch.rect.width as u32,
            height: patch.rect.height as u32,
        };
        if size.width == 0 || size.height == 0 {
            continue;
        }
        let bitmap = target.CreateBitmap(
            size,
            Some(patch.pixels.as_ptr() as *const _),
            size.width * 4,
            &props,
        )?;
        let dst = D2D_RECT_F {
            left: viewport.origin.x + patch.rect.x as f32 * viewport.scale,
            top: viewport.origin.y + patch.rect.y as f32 * viewport.scale,
            right: viewport.origin.x + patch.rect.right() as f32 * viewport.scale,
            bottom: viewport.origin.y + patch.rect.bottom() as f32 * viewport.scale,
        };
        let src = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: patch.rect.width as f32,
            bottom: patch.rect.height as f32,
        };
        target.DrawBitmap(
            &bitmap,
            Some(&dst),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            Some(&src),
        );
    }
    Ok(())
}

/// Transient `#D9FF38` preview overlay for active Magic Eraser or Simplify gestures.
pub(super) unsafe fn draw_draft(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    draft: Option<&super::inpaint_job::Draft>,
    viewport: Viewport,
) {
    let Some(draft) = draft else {
        return;
    };
    let saved = brush.GetColor();
    brush.SetColor(&ACCENT);
    if draft.brush_mode {
        let width = (draft.brush_size * viewport.scale).max(2.0);
        brush.SetColor(&D2D1_COLOR_F { a: 0.35, ..ACCENT });
        for pair in draft.points.windows(2) {
            let a = D2D_POINT_2F {
                x: viewport.origin.x + pair[0].x * viewport.scale,
                y: viewport.origin.y + pair[0].y * viewport.scale,
            };
            let b = D2D_POINT_2F {
                x: viewport.origin.x + pair[1].x * viewport.scale,
                y: viewport.origin.y + pair[1].y * viewport.scale,
            };
            target.DrawLine(a, b, brush, width, None);
        }
        if let Some(&last) = draft.points.last() {
            let r = (draft.brush_size * 0.5 * viewport.scale).max(2.0);
            brush.SetColor(&ACCENT);
            target.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: viewport.origin.x + last.x * viewport.scale,
                        y: viewport.origin.y + last.y * viewport.scale,
                    },
                    radiusX: r,
                    radiusY: r,
                },
                brush,
                1.25,
                None,
            );
        }
    } else if draft.points.len() >= 2 {
        let a = draft.points[0];
        let b = draft.points[draft.points.len() - 1];
        let rect = D2D_RECT_F {
            left: viewport.origin.x + a.x.min(b.x) * viewport.scale,
            top: viewport.origin.y + a.y.min(b.y) * viewport.scale,
            right: viewport.origin.x + a.x.max(b.x) * viewport.scale,
            bottom: viewport.origin.y + a.y.max(b.y) * viewport.scale,
        };
        brush.SetColor(&D2D1_COLOR_F { a: 0.14, ..ACCENT });
        target.FillRectangle(&rect, brush);
        brush.SetColor(&ACCENT);
        target.DrawRectangle(&rect, brush, 1.5, None);
    }
    brush.SetColor(&saved);
}

#[allow(dead_code)]
fn _point_unused(_: Point) {}
