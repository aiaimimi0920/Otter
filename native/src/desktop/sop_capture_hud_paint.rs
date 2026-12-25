//! Reusable DIB/DWrite surface; painted and clickable geometry share the same DIP layout.
use super::{HudButton, HudSnapshot, Layout, Notice, Phase};
use crate::{
    desktop::{
        render_frame,
        sop_capture_icons::{draw_icon, draw_shield},
    },
    software_dib::Bitmap,
    ui_text::text,
};
use otter_core::{
    sop_document::MAX_SOP_STEPS,
    wave3_prefs::{StepCaptureScope, StepCropMode},
};
use windows::{
    core::{w, Interface, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{GdiFlush, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION},
        },
        UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
    },
};

const DANGER: u32 = 0xF43F5E;
fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let component = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.0;
    D2D1_COLOR_F {
        r: component(16),
        g: component(8),
        b: component(0),
        a,
    }
}
fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}
pub(super) struct Surface {
    pub layout: Layout,
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    dw: IDWriteFactory,
    emphasis: IDWriteTextFormat,
    hint: IDWriteTextFormat,
    pub(super) bitmap: Bitmap,
}
impl Surface {
    pub unsafe fn new(layout: Layout) -> Result<Self> {
        let size = layout.pixels();
        let bitmap = Bitmap::new(D2D_SIZE_U {
            width: size.cx as u32,
            height: size.cy as u32,
        })?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dc = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: layout.dpi as f32,
            dpiY: layout.dpi as f32,
            ..Default::default()
        })?;
        dc.BindDC(
            bitmap.dc(),
            &RECT {
                right: size.cx,
                bottom: size.cy,
                ..Default::default()
            },
        )?;
        let target: ID2D1RenderTarget = dc.cast()?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = |size, weight| -> Result<_> {
            let fmt = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(fmt)
        };
        let emphasis = format(
            if layout.compact() { 12.0 } else { 13.0 },
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
        )?;
        let hint = format(12.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        Ok(Self {
            layout,
            target,
            brush,
            dw,
            emphasis,
            hint,
            bitmap,
        })
    }
    pub unsafe fn present(&self, hwnd: HWND, state: HudSnapshot) -> Result<()> {
        self.draw(state)?;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        UpdateLayeredWindow(
            hwnd,
            None,
            None,
            Some(&self.layout.pixels()),
            Some(self.bitmap.dc()),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
    }
    pub(super) unsafe fn draw(&self, state: HudSnapshot) -> Result<()> {
        render_frame::draw(&self.target, || {
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
            self.header(state);
            for (index, btn) in HudButton::ALL.into_iter().enumerate() {
                self.button(state, btn, index)?;
            }
            Ok(())
        })?;
        GdiFlush().ok()
    }
    unsafe fn header(&self, state: HudSnapshot) {
        let p = neuro_mini_ui::Palette::default();
        let w = self.layout.width as f32;
        let outer = rounded(
            D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w - 0.5,
                bottom: self.layout.height() as f32 - 0.5,
            },
            10.0,
        );
        let (rt, b) = (&self.target, &self.brush);
        b.SetColor(&color(p.surface, 0.99));
        rt.FillRoundedRectangle(&outer, b);
        b.SetColor(&color(p.muted, 0.42));
        rt.DrawRoundedRectangle(&outer, b, 1.0, None);
        let dot = |x, y, r| {
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x, y },
                    radiusX: r,
                    radiusY: r,
                },
                b,
            )
        };
        b.SetColor(&color(p.muted, 0.8));
        for x in [11.0, 15.0] {
            for y in [11.0, 15.0, 19.0] {
                dot(x, y, 1.0);
            }
        }
        let tone = match state.phase {
            Phase::ConfirmDiscard | Phase::Cancelling => DANGER,
            Phase::Finishing => 0x06B6D4,
            Phase::Recording if state.paused || state.full() => p.signal,
            Phase::Recording => 0x22C55E,
        };
        let notice = state.notice.filter(|_| state.phase == Phase::Recording);
        if matches!(notice, Some((Notice::Privacy, _))) {
            draw_shield(rt, b, 30.0, 15.0, color(p.signal, 1.0));
        } else {
            b.SetColor(&color(tone, 0.17));
            dot(30.0, 15.0, 7.0);
            b.SetColor(&color(tone, 1.0));
            dot(30.0, 15.0, 3.5);
        }
        let label = |value: &str, fmt: &IDWriteTextFormat, left, top, right, rgb| {
            b.SetColor(&color(rgb, 1.0));
            rt.DrawText(
                &HSTRING::from(value),
                fmt,
                &D2D_RECT_F {
                    left,
                    top,
                    right,
                    bottom: top + 24.0,
                },
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        };
        label(
            text(state.status()),
            &self.emphasis,
            43.0,
            3.0,
            140.0,
            p.text,
        );
        let count = format!("{:02} / {MAX_SOP_STEPS}", state.step_count);
        let count_x = if self.layout.compact() {
            w - 64.0
        } else {
            142.0
        };
        label(&count, &self.emphasis, count_x, 3.0, count_x + 60.0, p.text);
        let (left, top) = if self.layout.compact() {
            (11.0, 25.0)
        } else {
            b.SetColor(&color(p.muted, 0.4));
            rt.DrawLine(
                D2D_POINT_2F { x: 198.0, y: 9.0 },
                D2D_POINT_2F { x: 198.0, y: 21.0 },
                b,
                1.0,
                None,
            );
            (210.0, 3.0)
        };
        let hint_tone = if notice.is_some() || state.phase == Phase::ConfirmDiscard {
            p.signal
        } else {
            p.muted
        };
        label(
            text(state.hint()),
            &self.hint,
            left,
            top,
            w - 9.0,
            hint_tone,
        );
    }
    unsafe fn button(&self, state: HudSnapshot, btn: HudButton, index: usize) -> Result<()> {
        let (rt, b) = (&self.target, &self.brush);
        let p = neuro_mini_ui::Palette::default();
        let rc = self.layout.button(index);
        let enabled = state.enabled(btn);
        let hot = enabled && state.hover == Some(btn);
        let pressed = hot && state.pressed == Some(btn);
        let confirm = state.phase == Phase::ConfirmDiscard;
        let primary = enabled && btn == HudButton::Finish;
        let danger = (primary && confirm) || (!confirm && btn == HudButton::Cancel && hot);
        let active =
            enabled && btn == HudButton::CropMode && state.crop_mode == StepCropMode::Focus;
        let bg = match () {
            _ if primary && confirm => color(DANGER, if hot { 0.36 } else { 0.22 }),
            _ if primary => color(
                p.signal,
                if pressed {
                    0.68
                } else if hot {
                    1.0
                } else {
                    0.92
                },
            ),
            _ if danger => color(DANGER, 0.16),
            _ if active => color(p.signal, if hot { 0.20 } else { 0.09 }),
            _ if hot => color(0x18222C, 1.0),
            _ => color(p.control, 1.0),
        };
        let outline = rounded(rc, 6.0);
        b.SetColor(&bg);
        rt.FillRoundedRectangle(&outline, b);
        if !primary || confirm {
            b.SetColor(&color(
                if danger {
                    DANGER
                } else if active {
                    p.signal
                } else {
                    p.muted
                },
                if pressed {
                    1.0
                } else if hot || active || danger {
                    0.55
                } else {
                    0.17
                },
            ));
            rt.DrawRoundedRectangle(&outline, b, 1.0, None);
        }
        let ink = if !enabled {
            color(p.muted, 0.68)
        } else if primary && !confirm {
            color(0x090C11, 1.0)
        } else if active {
            color(p.signal, 1.0)
        } else {
            color(p.text, 1.0)
        };
        let value = HSTRING::from(text(state.label(btn)));
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let layout = self.dw.CreateTextLayout(
            &value,
            &self.emphasis,
            rc.right - rc.left,
            rc.bottom - rc.top,
        )?;
        layout.GetMetrics(&mut metrics)?;
        let icon = !self.layout.compact()
            && rc.right - rc.left >= metrics.width + 27.0
            && !(confirm && enabled);
        let mut x = (rc.left + rc.right - metrics.width) * 0.5;
        if icon {
            draw_icon(
                rt,
                b,
                btn,
                x - 3.0,
                (rc.top + rc.bottom) * 0.5,
                ink,
                state.scope == StepCaptureScope::Window,
                state.crop_mode == StepCropMode::Focus,
                state.paused,
            );
            x += 10.0;
        }
        b.SetColor(&ink);
        rt.DrawTextLayout(
            D2D_POINT_2F { x, y: rc.top },
            &layout,
            b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
        Ok(())
    }
}
