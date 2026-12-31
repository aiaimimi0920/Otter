//! Offscreen 32-bit premultiplied Direct2D/DirectWrite card renderer and layered presentation for `SilentToast`.
use super::Tone;
use windows::core::{w, Result};
use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;

pub(super) struct DrawSpec<'a> {
    pub tone: Tone,
    pub accent: Option<u32>,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub action_label: Option<&'a str>,
    pub hover_button: bool,
    pub alpha: u8,
    pub phase: f32,
}

fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    let ch = |shift: u32| ((hex >> shift) & 0xffu32) as f32 / 255.0;
    D2D1_COLOR_F {
        r: ch(16),
        g: ch(8),
        b: ch(0),
        a,
    }
}

fn rrect(left: f32, top: f32, right: f32, bottom: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        },
        radiusX: r,
        radiusY: r,
    }
}

pub(in crate::desktop) unsafe fn text_layout(
    dw: &IDWriteFactory,
    text: &str,
    size: f32,
    weight: i32,
    bounds: (f32, f32),
    center: bool,
) -> Result<(IDWriteTextLayout, f32)> {
    let format = dw.CreateTextFormat(
        w!("Microsoft YaHei UI"),
        None,
        DWRITE_FONT_WEIGHT(weight),
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        w!(""),
    )?;
    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    format.SetTextAlignment(if center {
        DWRITE_TEXT_ALIGNMENT_CENTER
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    })?;
    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    let units: Vec<u16> = text.encode_utf16().collect();
    let layout = dw.CreateTextLayout(&units, &format, bounds.0.max(1.0), bounds.1.max(1.0))?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut metrics)?;
    Ok((layout, metrics.widthIncludingTrailingWhitespace))
}

pub(super) unsafe fn draw(
    target: &ID2D1DCRenderTarget,
    size: SIZE,
    dpi: u32,
    spec: &DrawSpec<'_>,
) -> Result<RECT> {
    let dw = super::super::annotation_text::shared_factory()?;
    let s = |v: f32| v * dpi as f32 / 96.0;
    let (w, h) = (size.cx as f32, size.cy as f32);
    use neuro_mini_ui::theme::Feedback;
    let theme = crate::desktop::strip_theme::current();
    let c = theme.colors();
    let accent = spec.accent.unwrap_or_else(|| match spec.tone {
        Tone::Loading => Feedback::Info.ink(theme),
        Tone::Success => Feedback::Success.ink(theme),
        Tone::Warning => c.accent,
    });
    let mut btn_rc = RECT::default();
    let btn_layout = spec
        .action_label
        .map(|label| -> Result<_> {
            let (layout, tw) = text_layout(&dw, label, s(11.5), 500, (s(120.0), s(26.0)), true)?;
            let (bw, bh) = ((tw.ceil() + s(18.0)).clamp(s(64.0), s(118.0)), s(28.0));
            let (right, top) = (w - s(10.0), (h - bh) * 0.5);
            btn_rc = RECT {
                left: (right - bw).round() as i32,
                top: top.round() as i32,
                right: right.round() as i32,
                bottom: (top + bh).round() as i32,
            };
            layout.SetMaxWidth(bw)?;
            layout.SetMaxHeight(bh)?;
            Ok(layout)
        })
        .transpose()?;
    let text_left = s(22.0);
    let text_right = if btn_layout.is_some() {
        btn_rc.left as f32 - s(8.0)
    } else {
        w - s(12.0)
    };
    let text_w = (text_right - text_left).max(s(40.0));
    let has_sub = !spec.subtitle.is_empty();
    let (title_y, title_h) = if has_sub {
        (s(8.0), s(19.0))
    } else {
        (s(6.0), h - s(12.0))
    };
    let (title_layout, _) = text_layout(&dw, spec.title, s(12.5), 600, (text_w, title_h), false)?;
    let sub_layout = has_sub
        .then(|| {
            text_layout(&dw, spec.subtitle, s(11.0), 400, (text_w, s(16.0)), false).map(|(l, _)| l)
        })
        .transpose()?;
    let brush = target.CreateSolidColorBrush(&rgba(c.panel, 0.96), None)?;
    let draw_text = |l: &IDWriteTextLayout, x: f32, y: f32, hex: u32, a: f32| {
        brush.SetColor(&rgba(hex, a));
        target.DrawTextLayout(
            D2D_POINT_2F { x, y },
            l,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    };
    super::super::render_frame::draw(target, || {
        target.Clear(Some(&D2D1_COLOR_F::default()));
        let card = rrect(0.5, 0.5, w - 0.5, h - 0.5, s(6.0));
        brush.SetColor(&rgba(c.panel, 0.96));
        target.FillRoundedRectangle(&card, &brush);
        brush.SetColor(&rgba(c.edge, 0.98));
        target.DrawRoundedRectangle(&card, &brush, s(1.0).max(1.0), None);
        brush.SetColor(&rgba(accent, 0.96));
        target.FillRoundedRectangle(
            &rrect(s(10.0), s(11.0), s(12.5), h - s(11.0), s(1.0)),
            &brush,
        );
        if spec.tone == Tone::Loading {
            let (l, r) = (s(16.0), w - s(16.0));
            let seg = (r - l).max(s(40.0)) * 0.34;
            let x = l + ((r - l).max(s(40.0)) - seg) * spec.phase.clamp(0.0, 1.0);
            brush.SetColor(&rgba(accent, 0.9));
            target.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top: h - s(2.5),
                    right: x + seg,
                    bottom: h - s(1.0),
                },
                &brush,
            );
        }
        draw_text(&title_layout, text_left, title_y, c.text, 0.98);
        if let Some(sub) = &sub_layout {
            draw_text(sub, text_left, s(28.0), c.muted, 0.95);
        }
        if let Some(btn) = &btn_layout {
            let pill = rrect(
                btn_rc.left as f32 + 0.5,
                btn_rc.top as f32 + 0.5,
                btn_rc.right as f32 - 0.5,
                btn_rc.bottom as f32 - 0.5,
                s(5.0),
            );
            brush.SetColor(&rgba(
                if spec.hover_button { c.hot } else { c.control },
                0.98,
            ));
            target.FillRoundedRectangle(&pill, &brush);
            let (stroke, sa) = if spec.hover_button {
                (accent, 0.95)
            } else {
                (c.edge, 0.95)
            };
            brush.SetColor(&rgba(stroke, sa));
            target.DrawRoundedRectangle(&pill, &brush, 1.0, None);
            draw_text(btn, btn_rc.left as f32, btn_rc.top as f32, c.text, 1.0);
        }
        Ok(())
    })?;
    Ok(btn_rc)
}
