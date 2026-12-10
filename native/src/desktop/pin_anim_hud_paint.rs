//! Only the final visible window draw receives this immutable HUD snapshot.
use super::pin_anim_player::Session;
use otter_core::anim_playback_model::{Layout, Part, Rect};
use std::time::Instant;
use windows::{
    core::{w, Result},
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
};

pub(super) struct Hud {
    paused: bool,
    show: bool,
    badge: Option<String>,
    index: usize,
    last: usize,
    rate: &'static str,
}

impl Hud {
    pub fn from_session(s: &Session) -> Self {
        let last = s.control.last();
        Self {
            paused: !s.control.playing,
            show: s.hud(),
            badge: (s.control.playing && Instant::now() < s.badge)
                .then(|| format!("{} · {}f", s.sequence.format().label(), last + 1)),
            index: s.control.index,
            last,
            rate: s.control.speed.label(),
        }
    }
}

fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let get = |bits| ((rgb >> bits) & 255u32) as f32 / 255.0;
    D2D1_COLOR_F {
        r: get(16),
        g: get(8),
        b: get(0),
        a,
    }
}

pub(super) unsafe fn paint(
    hud: &Hud,
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    let size = target.GetSize();
    let before = brush.GetColor();
    let result = draw(hud, target, brush, size.width, size.height);
    brush.SetColor(&before);
    result
}

unsafe fn draw(
    hud: &Hud,
    t: &ID2D1RenderTarget,
    b: &ID2D1SolidColorBrush,
    w: f32,
    h: f32,
) -> Result<()> {
    if hud.paused && w > 2.0 && h > 2.0 {
        b.SetColor(&color(0xf59e0b, 1.0));
        t.DrawRectangle(
            &rect(Rect {
                x: 1.0,
                y: 1.0,
                w: w - 2.0,
                h: h - 2.0,
            }),
            b,
            1.5,
            None,
        );
    }
    if !hud.show && hud.badge.is_none() {
        return Ok(());
    }
    let factory = super::annotation_text::shared_factory()?;
    let text = factory.CreateTextFormat(
        w!("Segoe UI"),
        None,
        DWRITE_FONT_WEIGHT_MEDIUM,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        12.0,
        w!("en-US"),
    )?;
    text.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    text.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    text.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    if let Some(label) = hud.badge.as_ref().filter(|_| w >= 110.0 && h >= 58.0) {
        let at = Rect {
            x: w - 106.0,
            y: 8.0,
            w: 98.0,
            h: 22.0,
        };
        pill(t, b, at);
        draw_text(t, b, &text, at, label);
    }
    if let Some(layout) = hud.show.then(|| Layout::new(w, h)).flatten() {
        pill(t, b, layout.bounds);
        let compact = w < 150.0;
        let toggle = if hud.paused { "▶" } else { "Ⅱ" };
        for (part, at) in layout.parts() {
            let label = match part {
                Part::Toggle if compact => {
                    if at.w >= 56.0 {
                        draw_text(
                            t,
                            b,
                            &text,
                            at,
                            &format!("{toggle} {}/{}", hud.index + 1, hud.last + 1),
                        );
                        continue;
                    }
                    toggle
                }
                Part::Toggle => toggle,
                Part::Previous => "←",
                Part::Next => "→",
                Part::Rate => hud.rate,
                Part::Extract => "📸",
                Part::Track => {
                    let y = at.y + at.h * 0.5;
                    let x = at.x + 6.0;
                    let end = at.x + at.w - 6.0;
                    let pos = x + (end - x) * hud.index as f32 / hud.last as f32;
                    b.SetColor(&color(0x64748b, 1.0));
                    t.DrawLine(
                        D2D_POINT_2F { x, y },
                        D2D_POINT_2F { x: end, y },
                        b,
                        2.0,
                        None,
                    );
                    b.SetColor(&color(0xe2e8f0, 1.0));
                    t.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: pos, y },
                            radiusX: 4.0,
                            radiusY: 4.0,
                        },
                        b,
                    );
                    continue;
                }
            };
            draw_text(t, b, &text, at, label);
        }
    }
    Ok(())
}

unsafe fn pill(t: &ID2D1RenderTarget, b: &ID2D1SolidColorBrush, at: Rect) {
    let r = D2D1_ROUNDED_RECT {
        rect: rect(at),
        radiusX: 9.0,
        radiusY: 9.0,
    };
    b.SetColor(&color(0x0f172a, 0.9));
    t.FillRoundedRectangle(&r, b);
    b.SetColor(&color(0x334155, 1.0));
    t.DrawRoundedRectangle(&r, b, 1.0, None);
}

unsafe fn draw_text(
    t: &ID2D1RenderTarget,
    b: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    at: Rect,
    label: &str,
) {
    let mut buf = [0; 32];
    let mut n = 0;
    for (i, code) in label.encode_utf16().take(buf.len()).enumerate() {
        buf[i] = code;
        n += 1;
    }
    b.SetColor(&color(0xf1f5f9, 1.0));
    t.DrawText(
        &buf[..n],
        fmt,
        &rect(at),
        b,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}
