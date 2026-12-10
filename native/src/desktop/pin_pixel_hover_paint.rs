//! Readings contain only a pixel from the fully composed presentation, never source-image bytes.
use crate::desktop::pin_pixel_grid_paint::Geometry;
use windows::{
    core::{w, Result},
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
};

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
        let format = factory.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            12.0,
            w!("en-US"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let text: Vec<u16> = self.caption().encode_utf16().collect();
        let layout = factory.CreateTextLayout(&text, &format, 300.0, 30.0)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let (mut dx, mut dy) = (0.0, 0.0);
        target.GetDpi(&mut dx, &mut dy);
        let sx = 96.0 / dx;
        let sy = 96.0 / dy;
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
        let rect = D2D_RECT_F {
            left: (right - metrics.widthIncludingTrailingWhitespace - 12.0).max(0.0),
            top: (bottom - metrics.height - 8.0).max(0.0),
            right,
            bottom,
        };
        brush.SetColor(&D2D1_COLOR_F {
            r: 0.04,
            g: 0.05,
            b: 0.07,
            a: 0.92,
        });
        target.FillRectangle(&rect, &brush);
        brush.SetColor(&D2D1_COLOR_F {
            r: 0.95,
            g: 0.96,
            b: 0.98,
            a: 1.0,
        });
        target.DrawTextLayout(
            D2D_POINT_2F {
                x: rect.left + 6.0,
                y: rect.top + 4.0,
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
