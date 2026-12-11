//! Readings contain only a pixel from the fully composed presentation, never source-image bytes.
use crate::desktop::pin_pixel_grid_paint::Geometry;
use std::sync::OnceLock;
use windows::{
    core::{w, Result},
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
};

fn hover_text_format() -> Result<&'static IDWriteTextFormat> {
    static FORMAT: OnceLock<IDWriteTextFormat> = OnceLock::new();
    if let Some(fmt) = FORMAT.get() {
        return Ok(fmt);
    }
    unsafe {
        let factory = crate::desktop::annotation_text::shared_factory()?;
        let fmt = factory.CreateTextFormat(
            w!("Consolas"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.5,
            w!(""),
        )?;
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let _ = FORMAT.set(fmt);
    }
    Ok(FORMAT.get().expect("initialized"))
}

pub(super) struct Reading {
    pub cell: D2D_RECT_F,
    pub pixel: (u32, u32),
    pub rgb: [u8; 3],
}
impl Reading {
    pub fn from_presented(geometry: Geometry, point: (f32, f32), bgra: &[u8]) -> Option<Self> {
        let pixel = geometry.hit(point)?;
        let [b, g, r, a] = *<&[u8; 4]>::try_from(bgra).ok()?;
        let straight = |value: u8| {
            if a == 0 {
                0
            } else {
                ((u32::from(value) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
            }
        };
        Some(Self {
            cell: geometry.cell(pixel),
            pixel,
            rgb: [straight(r), straight(g), straight(b)],
        })
    }
    fn caption(&self) -> String {
        format!(
            "({}, {}) · #{:02X}{:02X}{:02X}",
            self.pixel.0, self.pixel.1, self.rgb[0], self.rgb[1], self.rgb[2]
        )
    }
    pub unsafe fn paint(&self, target: &ID2D1RenderTarget) -> Result<()> {
        let factory = crate::desktop::annotation_text::shared_factory()?;
        let format = hover_text_format()?;
        let text: Vec<u16> = self.caption().encode_utf16().collect();
        let layout = factory.CreateTextLayout(&text, format, 300.0, 30.0)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let (mut dx, mut dy) = (0.0, 0.0);
        target.GetDpi(&mut dx, &mut dy);
        let sx = 96.0 / dx.max(24.0);
        let sy = 96.0 / dy.max(24.0);
        let cell = D2D_RECT_F {
            left: self.cell.left * sx,
            top: self.cell.top * sy,
            right: self.cell.right * sx,
            bottom: self.cell.bottom * sy,
        };
        let luma = (u32::from(self.rgb[0]) * 299
            + u32::from(self.rgb[1]) * 587
            + u32::from(self.rgb[2]) * 114)
            / 1000;
        let contrast = if luma > 140 { 0.0 } else { 1.0 };
        let brush = target.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: contrast,
                g: contrast,
                b: contrast,
                a: 1.0,
            },
            None,
        )?;
        let _restore = crate::desktop::render_frame::save_transform(target);
        let mut identity = Default::default();
        target.GetTransform(&mut identity);
        identity.M11 = 1.0;
        identity.M22 = 1.0;
        identity.M12 = 0.0;
        identity.M21 = 0.0;
        identity.M31 = 0.0;
        identity.M32 = 0.0;
        target.SetTransform(&identity);
        target.DrawRectangle(&cell, &brush, 1.5 * sx.min(sy), None);
        let size = target.GetSize();
        let right = (size.width - 8.0).max(0.0);
        let bottom = (size.height - 8.0).max(0.0);
        let swatch = 10.0f32;
        let pill_w = swatch + 6.0 + metrics.widthIncludingTrailingWhitespace + 14.0;
        let pill_h = metrics.height.max(swatch) + 8.0;
        let rect = D2D_RECT_F {
            left: (right - pill_w).max(0.0),
            top: (bottom - pill_h).max(0.0),
            right,
            bottom,
        };
        let pill = D2D1_ROUNDED_RECT {
            rect,
            radiusX: 5.0,
            radiusY: 5.0,
        };
        brush.SetColor(&D2D1_COLOR_F {
            r: 9.0 / 255.0,
            g: 12.0 / 255.0,
            b: 17.0 / 255.0,
            a: 0.94,
        });
        target.FillRoundedRectangle(&pill, &brush);
        brush.SetColor(&D2D1_COLOR_F {
            r: 40.0 / 255.0,
            g: 45.0 / 255.0,
            b: 55.0 / 255.0,
            a: 1.0,
        });
        target.DrawRoundedRectangle(&pill, &brush, 1.0, None);
        let sw_top = rect.top + (pill_h - swatch) * 0.5;
        let sw = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left + 7.0,
                top: sw_top,
                right: rect.left + 7.0 + swatch,
                bottom: sw_top + swatch,
            },
            radiusX: 2.0,
            radiusY: 2.0,
        };
        brush.SetColor(&D2D1_COLOR_F {
            r: f32::from(self.rgb[0]) / 255.0,
            g: f32::from(self.rgb[1]) / 255.0,
            b: f32::from(self.rgb[2]) / 255.0,
            a: 1.0,
        });
        target.FillRoundedRectangle(&sw, &brush);
        brush.SetColor(&D2D1_COLOR_F {
            r: 58.0 / 255.0,
            g: 66.0 / 255.0,
            b: 80.0 / 255.0,
            a: 1.0,
        });
        target.DrawRoundedRectangle(&sw, &brush, 1.0, None);
        brush.SetColor(&D2D1_COLOR_F {
            r: 247.0 / 255.0,
            g: 248.0 / 255.0,
            b: 239.0 / 255.0,
            a: 1.0,
        });
        target.DrawTextLayout(
            D2D_POINT_2F {
                x: rect.left + 7.0 + swatch + 6.0,
                y: rect.top + (pill_h - metrics.height) * 0.5,
            },
            &layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crisp_pixel_hover_uses_only_presented_color_and_half_open_cell() {
        let geometry = Geometry {
            origin: (0.0, 0.0),
            step: (8.0, 8.0),
            source: (4, 4),
            bounds: D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: 32.0,
                bottom: 32.0,
            },
        };
        for (bgra, expected) in [
            ([0, 0, 0, 255], [0, 0, 0]),
            ([16, 32, 64, 128], [128, 64, 32]),
            ([80, 90, 100, 0], [0, 0, 0]),
        ] {
            let reading = Reading::from_presented(geometry, (9.0, 17.0), &bgra).unwrap();
            assert_eq!(reading.pixel, (1, 2));
            assert_eq!(reading.rgb, expected);
            assert_eq!(reading.cell.left, 8.0);
            assert_eq!(reading.cell.top, 16.0);
            assert!(reading.caption().starts_with("(1, 2) · #"));
        }
        assert!(Reading::from_presented(geometry, (32.0, 1.0), &[0, 0, 0, 255]).is_none());
        assert!(Reading::from_presented(geometry, (1.0, 1.0), &[0, 0, 0]).is_none());
    }
}
