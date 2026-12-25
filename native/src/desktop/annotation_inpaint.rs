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

/// The double rim stays visible on white paper, dark panels and the selection itself.
unsafe fn ring(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    point: Point,
    width: f32,
    viewport: Viewport,
) {
    let radius = width * viewport.scale * 0.5;
    let circle = D2D1_ELLIPSE {
        point: D2D_POINT_2F {
            x: viewport.origin.x + point.x * viewport.scale,
            y: viewport.origin.y + point.y * viewport.scale,
        },
        radiusX: radius,
        radiusY: radius,
    };
    brush.SetColor(&D2D1_COLOR_F {
        r: 0.05,
        g: 0.07,
        b: 0.09,
        a: 0.9,
    });
    target.DrawEllipse(&circle, brush, 2.75, None);
    brush.SetColor(&ACCENT);
    target.DrawEllipse(&circle, brush, 1.25, None);
}

/// Draw the sweep once, not as overlapping translucent segments. The same round
/// footprint covers a tap, the start/end caps, and every turn in the stroke.
pub(super) unsafe fn draw_draft(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    draft: Option<&super::inpaint_job::Draft>,
    hover: Option<(Point, f32)>,
    viewport: Viewport,
    visible: Option<crate::crop_geometry::Rect>,
) -> Result<()> {
    let _clip = visible.map(|r| {
        super::render_frame::Clip::push(
            target,
            &D2D_RECT_F {
                left: viewport.origin.x + r.x as f32 * viewport.scale,
                top: viewport.origin.y + r.y as f32 * viewport.scale,
                right: viewport.origin.x + (r.x + r.width) as f32 * viewport.scale,
                bottom: viewport.origin.y + (r.y + r.height) as f32 * viewport.scale,
            },
        )
    });
    let saved = brush.GetColor();
    let Some(draft) = draft else {
        if let Some((point, width)) = hover {
            ring(target, brush, point, width, viewport);
            brush.SetColor(&saved);
        }
        return Ok(());
    };
    if draft.brush_mode {
        let Some(&last) = draft.points.last() else {
            return Ok(());
        };
        let mask = super::annotation_mosaic::mask_points(
            target,
            &draft.points,
            draft.brush_size,
            viewport,
        )?;
        brush.SetColor(&D2D1_COLOR_F { a: 0.35, ..ACCENT });
        target.FillGeometry(&mask, brush, None);
        ring(target, brush, last, draft.brush_size, viewport);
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Graphics::{Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*},
        System::Com::*,
    };

    #[test]
    fn magic_brush_preview_covers_taps_round_caps_and_retraces_once() {
        let _apt = crate::desktop::Apartment::new().unwrap();
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let out = wic
                .CreateBitmap(
                    128,
                    80,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )
                .unwrap();
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let target = factory
                .CreateWicBitmapRenderTarget(
                    &out,
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        dpiX: 96.,
                        dpiY: 96.,
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        ..Default::default()
                    },
                )
                .unwrap();
            let brush = target
                .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
                .unwrap();
            let viewport = Viewport {
                origin: Point { x: 8., y: 8. },
                scale: 2.,
            };
            let paint = |xs: &[f32]| {
                let draft = crate::desktop::inpaint_job::Draft {
                    tool: crate::editor::Tool::MagicEraser,
                    brush_mode: true,
                    brush_size: 14.,
                    points: xs.iter().map(|&x| Point { x, y: 16. }).collect(),
                };
                target.BeginDraw();
                target.Clear(Some(&D2D1_COLOR_F::default()));
                draw_draft(
                    &target,
                    &brush,
                    Some(&draft),
                    None,
                    viewport,
                    Some(crate::crop_geometry::Rect {
                        x: 0.,
                        y: 0.,
                        width: 56.,
                        height: 32.,
                    }),
                )
                .unwrap();
                target.EndDraw(None, None).unwrap();
                let mut data = vec![0; 128 * 80 * 4];
                out.CopyPixels(std::ptr::null(), 128 * 4, &mut data)
                    .unwrap();
                move |x: usize, y: usize| data[(y * 128 + x) * 4 + 3]
            };
            let tap = paint(&[12.]);
            assert!(
                (70..110).contains(&tap(27, 40)),
                "tap must have a filled footprint"
            );
            let line = paint(&[12., 44.]);
            assert_eq!(line(22, 40), tap(27, 40));
            assert_eq!(line(19, 28), 0);
            let back = paint(&[12., 44., 12.]);
            assert_eq!(
                line(64, 40),
                back(64, 40),
                "crossing one's own stroke cannot darken the selection"
            );
            assert_eq!(back(105, 40), line(64, 40));
            assert_eq!(back(64, 55), 0);
            let edge = paint(&[1., 44.]);
            assert_eq!(edge(7, 40), 0, "no preview in the margin");
            assert_eq!(edge(8, 40), line(64, 40));
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F::default()));
            draw_draft(
                &target,
                &brush,
                None,
                Some((Point { x: 12., y: 16. }, 14.)),
                viewport,
                None,
            )
            .unwrap();
            target.EndDraw(None, None).unwrap();
            let mut data = vec![0; 128 * 80 * 4];
            out.CopyPixels(std::ptr::null(), 128 * 4, &mut data)
                .unwrap();
            let alpha = |x: usize| data[(40 * 128 + x) * 4 + 3];
            assert!(alpha(18) > 160 && alpha(45) > 160);
            assert_eq!((alpha(32), alpha(15), alpha(49)), (0, 0, 0));
        }
    }
}
