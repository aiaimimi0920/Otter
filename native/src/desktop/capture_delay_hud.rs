//! Direct2D launcher. Keep the alpha shadow outside the 368 × 42 DIP interaction surface.
use super::*;
use crate::{
    desktop::{
        layered_popup_surface, quick_access_paint::color, silent_capture_toast::text_layout,
        strip_theme,
    },
    software_dib::Bitmap,
    ui_text::text,
};
use neuro_mini_ui::theme::{Face, Graphite, Interaction};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
};

pub(super) struct Surface {
    target: ID2D1DCRenderTarget,
    dw: IDWriteFactory,
    bitmap: Bitmap,
    size: SIZE,
    pos: POINT,
    scale: f32,
}
impl Surface {
    pub(super) unsafe fn new(dpi: u32, pos: POINT) -> Result<Self> {
        let s = |v| crate::capture_loupe_layout::scale(v + 2 * PAD, dpi);
        let size = SIZE {
            cx: s(368),
            cy: s(42),
        };
        let (bitmap, _, dw, target) = layered_popup_surface::make_rt(size)?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        Ok(Self {
            target,
            dw,
            bitmap,
            size,
            pos,
            scale: dpi as f32 / 96.,
        })
    }
    pub(super) unsafe fn present(&self, hwnd: HWND, e: &Editor) -> Result<()> {
        self.paint(e, strip_theme::current())?;
        GdiFlush().ok()?;
        layered_popup_surface::submit(hwnd, self.pos, self.size, &self.bitmap)
    }
    unsafe fn paint(&self, e: &Editor, theme: Graphite) -> Result<()> {
        let rt = &self.target;
        let s = self.scale;
        let c = theme.colors();
        let pt = |x: f32, y: f32| D2D_POINT_2F {
            x: (x + PAD as f32) * s,
            y: (y + PAD as f32) * s,
        };
        let brush = rt.CreateSolidColorBrush(&color(c.panel, 1.), None)?;
        let tint = |rgb| brush.SetColor(&color(rgb, 1.));
        let round = |x: f32, y: f32, w: f32, h: f32, r: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pt(x, y).x,
                top: pt(x, y).y,
                right: pt(x + w, y + h).x,
                bottom: pt(x + w, y + h).y,
            },
            radiusX: r * s,
            radiusY: r * s,
        };
        let fill = |r: D2D1_ROUNDED_RECT, rgb| {
            tint(rgb);
            rt.FillRoundedRectangle(&r, &brush);
        };
        let line = |x, y, u, v| rt.DrawLine(pt(x, y), pt(u, v), &brush, 1.35 * s, None);
        let dashed = |x: f32| {
            for i in [-5., -1., 3.] {
                for k in [-5., 5.] {
                    line(x + i, 21. + k, x + i + 2., 21. + k);
                    line(x + k, 21. + i, x + k, 23. + i);
                }
            }
        };
        let freeze = e.mode == Mode::DelayThenFreeze;
        let label = |key, width| {
            text_layout(
                &self.dw,
                text(key),
                12. * s,
                600,
                (width * s, 42. * s),
                true,
            )
            .map(|v| v.0)
        };
        let labels = [
            label("delay-freeze", 56.)?,
            label("delay-region", 56.)?,
            label(
                if freeze {
                    "delay-start"
                } else {
                    "delay-select"
                },
                40.,
            )?,
        ];
        let (digits, _) = text_layout(
            &self.dw,
            &format!("{}s", e.seconds.text()),
            14. * s,
            700,
            (36. * s, 42. * s),
            true,
        )?;
        digits.SetFontFamilyName(
            w!("Consolas"),
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: (e.seconds.text().len() + 1) as u32,
            },
        )?;
        let style = |face, h| {
            theme.style(
                face,
                if e.pressed == Some(h) {
                    Interaction::Pressed
                } else if e.hover == Some(h) {
                    Interaction::Hover
                } else {
                    Interaction::Idle
                },
                false,
            )
        };
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F::default()));
        for n in (1..=6).rev() {
            let v = n as f32;
            brush.SetColor(&color(0, 0.036));
            rt.FillRoundedRectangle(
                &round(-v, 2. - v, 368. + v * 2., 42. + v * 2., 10. + v),
                &brush,
            );
        }
        let border = round(0.5 / s, 0.5 / s, 368. - 1. / s, 42. - 1. / s, 10.);
        fill(border, c.panel);
        tint(c.edge);
        rt.DrawRoundedRectangle(&border, &brush, 1., None);
        let rail = theme.style(Face::SegmentRail, Interaction::Idle, false);
        fill(round(6., 6., 160., 30., 7.), rail.fill);
        for (idx, h, selected) in [(0, Hit::Freeze, freeze), (1, Hit::Region, !freeze)] {
            let x = 6. + idx as f32 * 80.;
            let face = style(Face::Segment { selected }, h);
            if selected || e.hover == Some(h) {
                fill(round(x + 2., 8., 76., 26., 5.), face.fill);
            }
            tint(if selected && theme == Graphite::Dark {
                0xf4f6f7
            } else {
                c.text
            });
            rt.DrawTextLayout(
                pt(x + 19., 0.),
                &labels[idx],
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            tint(if selected { c.accent } else { face.ink });
            let center = x + 12.;
            if idx == 0 {
                for n in 0..6 {
                    let (dy, dx) = (n as f32 * std::f32::consts::PI / 3.).sin_cos();
                    line(center, 21., center + 6.4 * dx, 21. + 6.4 * dy);
                    for sign in [-1., 1.] {
                        line(
                            center + 3.5 * dx,
                            21. + 3.5 * dy,
                            center + 5. * dx + sign * 1.7 * dy,
                            21. + 5. * dy - sign * 1.7 * dx,
                        );
                    }
                }
            } else {
                dashed(center);
            }
        }
        tint(c.edge);
        line(173., 11., 173., 31.);
        fill(round(180., 7., 84., 28., 7.), rail.fill);
        for (h, x) in [(Hit::Minus, 192.), (Hit::Plus, 252.)] {
            if e.hover == Some(h) {
                fill(round(x - 10., 10., 20., 22., 4.), c.control);
            }
            tint(c.text);
            line(x - 4.5, 21., x + 4.5, 21.);
            if h == Hit::Plus {
                line(x, 16.5, x, 25.5);
            }
        }
        if e.seconds.editing || e.hover == Some(Hit::Value) {
            fill(round(205., 10., 34., 22., 4.), c.control);
        }
        if e.seconds.editing {
            let range = e.seconds.selection();
            let x = e.seconds.x(range.start);
            if range.is_empty() {
                tint(c.text);
                line(x, 13., x, 29.);
            } else {
                brush.SetColor(&color(c.accent, 0.28));
                rt.FillRoundedRectangle(
                    &round(x, 12., e.seconds.x(range.end) - x, 18., 2.),
                    &brush,
                );
            }
        }
        tint(c.text);
        rt.DrawTextLayout(pt(204., 0.), &digits, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        let primary = style(Face::Primary, Hit::Start);
        fill(round(272., 6., 62., 30., 7.), primary.fill);
        tint(primary.ink);
        rt.DrawTextLayout(
            pt(290., 0.),
            &labels[2],
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
        if freeze {
            for i in 0..10 {
                let v = i as f32;
                line(282. + v, 15.5 + v * 0.58, 282. + v, 26.5 - v * 0.58);
            }
        } else {
            dashed(286.);
        }
        let close = style(Face::Close, Hit::Close);
        if e.hover == Some(Hit::Close) {
            fill(round(338., 9., 24., 24., 6.), close.fill);
        }
        tint(close.ink);
        line(345.5, 16.5, 354.5, 25.5);
        line(345.5, 25.5, 354.5, 16.5);
        rt.EndDraw(None, None).map_err(Error::from)
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn capture_delay_launch_graphite_pixels() {
    unsafe {
        for dpi in [96, 144] {
            let surface = Surface::new(dpi, POINT::default()).unwrap();
            for theme in [Graphite::Dark, Graphite::Light] {
                for mode in [Mode::DelayThenFreeze, Mode::RegionFirst] {
                    surface
                        .paint(&Editor::new(Prefs { mode, seconds: 99 }), theme)
                        .unwrap();
                    GdiFlush().ok().unwrap();
                    let at = |x, y| {
                        let s = |v| crate::capture_loupe_layout::scale(v + PAD, dpi) as usize;
                        let p = surface.bitmap.pixels()[s(y) * surface.size.cx as usize + s(x)];
                        u32::from_le_bytes(p) & 0xffffff
                    };
                    let primary = theme.style(Face::Primary, Interaction::Idle, false).fill;
                    assert_eq!(at(278, 14), primary);
                    assert_eq!(at(170, 20), theme.colors().panel);
                    assert_ne!(at(190, 12), primary);
                    assert_eq!(surface.bitmap.pixels()[0][3], 0);
                    let idle = at(214, 13);
                    let mut editor = Editor::new(Prefs { mode, seconds: 99 });
                    editor.click(Hit::Value);
                    surface.paint(&editor, theme).unwrap();
                    GdiFlush().ok().unwrap();
                    assert_ne!(at(214, 13), idle, "selected number must be visible");
                }
            }
        }
    }
}
