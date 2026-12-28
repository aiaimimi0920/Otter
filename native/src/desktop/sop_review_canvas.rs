//! Keep the Direct2D device and current bitmap alive across hover/scroll paints, never across masks.
use super::*;
use crate::desktop::silent_capture_toast::text_layout;
use windows::Win32::Graphics::{
    DirectWrite::IDWriteFactory, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

pub(in crate::desktop::sop_review_window) struct Painter {
    pub rt: ID2D1DCRenderTarget,
    pub brush: ID2D1SolidColorBrush,
    dw: IDWriteFactory,
    cached: RefCell<Option<(Image, ID2D1Bitmap)>>,
}
impl Painter {
    pub(super) unsafe fn new() -> Result<Self> {
        let factory = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            ..Default::default()
        })?;
        let brush = rt.CreateSolidColorBrush(&color(current().colors().text, 1.), None)?;
        Ok(Self {
            rt,
            brush,
            dw: crate::desktop::annotation_text::shared_factory()?,
            cached: RefCell::default(),
        })
    }
    // Center icon and caption as one unit. Drop the icon first, then fit long translations
    // to the compact button; keep the existing ellipsis below the minimum legible size.
    pub(super) unsafe fn action_label(
        &self,
        r: Rect,
        a: Action,
        value: &str,
        ink: u32,
        active: bool,
        primary: bool,
    ) -> Result<()> {
        let cx = (r.left + r.right) * 0.5;
        let cy = (r.top + r.bottom) * 0.5;
        let icon = |x| draw_icon(&self.rt, &self.brush, a, x, cy, color(ink, 1.), active);
        if value.is_empty() {
            icon(cx);
            return Ok(());
        }
        let width = r.right - r.left;
        let size = if width < 86. { 12. } else { 13. };
        let bold = primary || active;
        let (layout, measured) = text_layout(
            &self.dw,
            value,
            size,
            if bold { 600 } else { 400 },
            (width - 4., r.bottom - r.top),
            false,
        )?;
        if measured > width - 4. {
            return self.label(
                value,
                rect(r.left + 2., r.top, r.right - 2., r.bottom),
                ink,
                (size * (width - 6.) / measured).max(11.),
                bold,
                true,
            );
        }
        let mut x = cx - measured * 0.5;
        if measured + 35. <= width {
            icon(x - 3.);
            x += 11.;
        }
        self.brush.SetColor(&color(ink, 1.));
        self.rt.DrawTextLayout(
            D2D_POINT_2F { x, y: r.top },
            &layout,
            &self.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
        Ok(())
    }
    pub(in crate::desktop::sop_review_window) unsafe fn fill(&self, r: Rect, c: u32) {
        self.brush.SetColor(&color(c, 1.));
        self.rt.FillRectangle(&r, &self.brush);
    }
    pub(in crate::desktop::sop_review_window) unsafe fn tile(
        &self,
        r: Rect,
        bg: u32,
        edge: u32,
        stroke: f32,
    ) {
        let shape = D2D1_ROUNDED_RECT {
            rect: inset(r, stroke * 0.5),
            radiusX: 6.,
            radiusY: 6.,
        };
        self.brush.SetColor(&color(bg, 1.));
        self.rt.FillRoundedRectangle(&shape, &self.brush);
        if stroke > 0. {
            self.brush.SetColor(&color(edge, 1.));
            self.rt
                .DrawRoundedRectangle(&shape, &self.brush, stroke, None);
        }
    }
    pub(in crate::desktop::sop_review_window) unsafe fn label(
        &self,
        value: &str,
        r: Rect,
        c: u32,
        size: f32,
        bold: bool,
        center: bool,
    ) -> Result<()> {
        let w = r.right - r.left;
        if w < 1. || value.is_empty() {
            return Ok(());
        }
        let make = |v: &str| {
            text_layout(
                &self.dw,
                v,
                size,
                if bold { 600 } else { 400 },
                (w, r.bottom - r.top),
                center,
            )
        };
        let (mut layout, measured) = make(value)?;
        if measured > w {
            let mut metrics = Default::default();
            let (mut trailing, mut inside) = (BOOL::default(), BOOL::default());
            layout.HitTestPoint(
                (w - size * 1.4).max(0.),
                1.,
                &mut trailing,
                &mut inside,
                &mut metrics,
            )?;
            let units: Vec<_> = value
                .encode_utf16()
                .take(metrics.textPosition as usize)
                .collect();
            layout = make(&format!("{}…", String::from_utf16_lossy(&units)))?.0;
        }
        self.brush.SetColor(&color(c, 1.));
        self.rt.DrawTextLayout(
            D2D_POINT_2F {
                x: r.left,
                y: r.top,
            },
            &layout,
            &self.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
        Ok(())
    }
    pub(in crate::desktop::sop_review_window) unsafe fn image(
        &self,
        img: &Image,
        dst: Rect,
        cache: bool,
    ) -> Result<()> {
        let mut slot = self.cached.borrow_mut();
        let old = slot
            .as_ref()
            .filter(|(i, _)| cache && i.pixels.same_storage(&img.pixels));
        let bitmap = if let Some((_, b)) = old {
            b.clone()
        } else {
            let b = self.rt.CreateBitmap(
                D2D_SIZE_U {
                    width: img.width,
                    height: img.height,
                },
                Some(img.pixels.as_ptr().cast()),
                img.width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )?;
            if cache {
                *slot = Some((img.clone(), b.clone()));
            }
            b
        };
        self.rt.DrawBitmap(
            &bitmap,
            Some(&dst),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        Ok(())
    }
}
