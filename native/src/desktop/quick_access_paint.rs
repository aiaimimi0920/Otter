//! Direct2D Graphite card painter for Quick Access.
//! Alpha-checkered `16:10` thumbnail, pure-vector badges & 6-icon row, mono dims pill, 2px countdown bar.
use super::{
    image::Image,
    quick_access_icons as icons,
    quick_access_input::{self as input, CardButton, CardHit},
};
use crate::win_prelude::foundation::*;
use otter_core::quick_access_model::scale_dip;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;

use neuro_mini_ui::theme::{Face, Feedback, Interaction};

pub(super) fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a,
    }
}

pub(super) fn rc_f(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

#[derive(Clone)]
pub(super) struct ThumbData {
    pub width: u32,
    pub height: u32,
    pub pixels: crate::pixels::Pixels,
}

/// Fast budgeted box-downscale to keep card rendering sharp without retaining full-res D2D bitmaps.
pub(super) fn build_thumbnail(image: &Image) -> Option<ThumbData> {
    const MAX_W: u32 = 480;
    const MAX_H: u32 = 300;
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let scale = (f64::from(MAX_W) / f64::from(image.width))
        .min(f64::from(MAX_H) / f64::from(image.height))
        .min(1.0);
    let tw = (f64::from(image.width) * scale).round().max(1.0) as u32;
    let th = (f64::from(image.height) * scale).round().max(1.0) as u32;
    let bytes = crate::viewport::checked_image_bytes(tw, th)?;
    let lease = crate::pixels::reserve(bytes)?;
    let mut out = vec![0u8; bytes];
    let sw = image.width as usize;
    let sh = image.height as usize;
    let src = image.pixels.as_ref();
    for y in 0..th as usize {
        let sy = (y * sh / th as usize).min(sh - 1);
        for x in 0..tw as usize {
            let sx = (x * sw / tw as usize).min(sw - 1);
            let si = (sy * sw + sx) * 4;
            let di = (y * tw as usize + x) * 4;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    Some(ThumbData {
        width: tw,
        height: th,
        pixels: crate::pixels::Pixels::from_reserved(out, lease),
    })
}

pub(super) struct CardSpec {
    pub text: Option<std::sync::Arc<str>>,
    pub thumb: Option<ThumbData>,
    pub src_width: u32,
    pub src_height: u32,
    pub locked: bool,
    pub selected: bool,
    pub has_qr: bool,
    pub delivered: Option<CardButton>,
    pub ocr_busy: bool,
    pub showing_notice: bool,
    pub card_hovered: bool,
    pub hot_hit: Option<CardHit>,
    pub remaining: f32,
    pub overflow_above: usize,
    pub overflow_below: usize,
}

unsafe fn create_dwrite_format(
    dw: &IDWriteFactory,
    family: windows::core::PCWSTR,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Option<IDWriteTextFormat> {
    let fmt = dw
        .CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            windows::core::w!(""),
        )
        .ok()?;
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    Some(fmt)
}

unsafe fn draw_checker(
    rt: &ID2D1DCRenderTarget,
    rect: RECT,
    dpi: u32,
) -> windows::core::Result<()> {
    let cell = scale_dip(8, dpi).max(4);
    let c = super::strip_theme::current().colors();
    let a = rt.CreateSolidColorBrush(&color(c.low, 1.0), None)?;
    let b = rt.CreateSolidColorBrush(&color(c.line, 1.0), None)?;
    rt.FillRectangle(&rc_f(rect), &a);
    let mut y = rect.top;
    let mut row = 0usize;
    while y < rect.bottom {
        let mut x = rect.left + ((row & 1) as i32 * cell);
        while x < rect.right {
            let tile = D2D_RECT_F {
                left: x as f32,
                top: y as f32,
                right: (x + cell).min(rect.right) as f32,
                bottom: (y + cell).min(rect.bottom) as f32,
            };
            rt.FillRectangle(&tile, &b);
            x += cell * 2;
        }
        y += cell;
        row += 1;
    }
    Ok(())
}

pub(super) unsafe fn paint_card(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    dw: &IDWriteFactory,
    size: SIZE,
    dpi: u32,
    spec: &CardSpec,
) -> windows::core::Result<()> {
    let s = dpi.clamp(96, 768) as f32 / 96.0;
    let (w, h) = (size.cx, size.cy);
    let rad = 8.0 * s;
    let outer = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: w as f32 - 0.5,
            bottom: h as f32 - 0.5,
        },
        radiusX: rad,
        radiusY: rad,
    };
    let theme = crate::desktop::strip_theme::current();
    let c = theme.colors();
    let bg = rt.CreateSolidColorBrush(&color(c.panel, 0.98), None)?;
    let border_rgb = if spec.selected {
        c.accent
    } else if spec.card_hovered {
        c.scroll
    } else {
        c.edge
    };
    let border = rt.CreateSolidColorBrush(&color(border_rgb, 1.0), None)?;
    rt.BeginDraw();
    rt.Clear(Some(&D2D1_COLOR_F::default()));
    rt.FillRoundedRectangle(&outer, &bg);

    // 16:10 alpha-checkered thumbnail area.
    let thumb = input::thumb_rect(w, h, dpi);
    let thumb_rr = D2D1_ROUNDED_RECT {
        rect: rc_f(thumb),
        radiusX: 5.0 * s,
        radiusY: 5.0 * s,
    };
    if let Some(text) = &spec.text {
        let paper = rt.CreateSolidColorBrush(&color(c.low, 1.0), None)?;
        rt.FillRoundedRectangle(&thumb_rr, &paper);
        if let Some(fmt) = create_dwrite_format(
            dw,
            windows::core::w!("Segoe UI"),
            12.0 * s,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        ) {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            let ink = rt.CreateSolidColorBrush(&color(c.text, 1.0), None)?;
            let mut body = thumb_rr.rect;
            body.top += 28.0 * s;
            body.left += 8.0 * s;
            body.right -= 8.0 * s;
            body.bottom -= 5.0 * s;
            let excerpt: Vec<_> = text
                .trim_start()
                .chars()
                .take(256)
                .collect::<String>()
                .encode_utf16()
                .collect();
            rt.DrawText(
                &excerpt,
                &fmt,
                &body,
                &ink,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    } else if let Ok(clip_geo) = factory.CreateRoundedRectangleGeometry(&thumb_rr) {
        let layer = rt.CreateLayer(None)?;
        let mut mask_transform = D2D1_LAYER_PARAMETERS::default().maskTransform;
        mask_transform.M11 = 1.0;
        mask_transform.M22 = 1.0;
        rt.PushLayer(
            &D2D1_LAYER_PARAMETERS {
                contentBounds: rc_f(thumb),
                geometricMask: std::mem::ManuallyDrop::new(Some(clip_geo.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: mask_transform,
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            },
            &layer,
        );
        let _ = draw_checker(rt, thumb, dpi);
        if let Some(data) = spec.thumb.as_ref() {
            if let Ok(bmp) = rt.CreateBitmap(
                D2D_SIZE_U {
                    width: data.width,
                    height: data.height,
                },
                Some(data.pixels.as_ptr().cast()),
                data.width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            ) {
                let tw = (thumb.right - thumb.left) as f32;
                let th = (thumb.bottom - thumb.top) as f32;
                let fit = (tw / data.width as f32).min(th / data.height as f32);
                let dw_px = data.width as f32 * fit;
                let dh_px = data.height as f32 * fit;
                let dx = thumb.left as f32 + (tw - dw_px) * 0.5;
                let dy = thumb.top as f32 + (th - dh_px) * 0.5;
                rt.DrawBitmap(
                    &bmp,
                    Some(&D2D_RECT_F {
                        left: dx,
                        top: dy,
                        right: dx + dw_px,
                        bottom: dy + dh_px,
                    }),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
        rt.PopLayer();
    }

    // Top-left Lock & optional QR pure-vector badges.
    let pill_bg = rt.CreateSolidColorBrush(&color(c.panel, 0.96), None)?;
    let pill_border = rt.CreateSolidColorBrush(&color(c.edge, 0.9), None)?;
    if spec.locked || spec.card_hovered {
        let lr = input::lock_badge_rect(dpi);
        let hot = spec.hot_hit == Some(CardHit::LockBadge);
        let lrr = D2D1_ROUNDED_RECT {
            rect: rc_f(lr),
            radiusX: 4.0 * s,
            radiusY: 4.0 * s,
        };
        let selected = theme.style(Face::Segment { selected: true }, Interaction::Idle, false);
        let b = if spec.locked {
            rt.CreateSolidColorBrush(&color(selected.fill, 0.98), None)?
        } else {
            pill_bg.clone()
        };
        rt.FillRoundedRectangle(&lrr, &b);
        rt.DrawRoundedRectangle(&lrr, &pill_border, 1.0, None);
        let ic = rt.CreateSolidColorBrush(
            &color(
                if spec.locked {
                    selected.ink
                } else if hot {
                    c.accent
                } else {
                    c.muted
                },
                1.0,
            ),
            None,
        )?;
        icons::draw_lock(
            rt,
            factory,
            (lr.left + lr.right) as f32 * 0.5,
            (lr.top + lr.bottom) as f32 * 0.5,
            s * 0.92,
            spec.locked,
            &ic,
        );
    }
    if spec.has_qr {
        let qr = input::qr_badge_rect(dpi);
        let hot = spec.hot_hit == Some(CardHit::QrBadge);
        let qrr = D2D1_ROUNDED_RECT {
            rect: rc_f(qr),
            radiusX: 4.0 * s,
            radiusY: 4.0 * s,
        };
        rt.FillRoundedRectangle(&qrr, &pill_bg);
        rt.DrawRoundedRectangle(&qrr, &pill_border, 1.0, None);
        let ic =
            rt.CreateSolidColorBrush(&color(if hot { c.accent } else { c.text }, 1.0), None)?;
        icons::draw_qr_finder(
            rt,
            (qr.left + qr.right) as f32 * 0.5,
            (qr.top + qr.bottom) as f32 * 0.5,
            s * 0.92,
            &ic,
        );
    }

    // Top-right compact mono dimensions badge (`1280×720`) + optional overflow indicator.
    if let Some(fmt) = create_dwrite_format(
        dw,
        windows::core::w!("Consolas"),
        9.5 * s,
        DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_TEXT_ALIGNMENT_CENTER,
    ) {
        if !spec.showing_notice {
            let txt = match &spec.text {
                Some(text) => format!("Aa · {}", text.chars().count()),
                None => format!("{}×{}", spec.src_width, spec.src_height),
            };
            let wide: Vec<u16> = txt.encode_utf16().collect();
            let pw = (wide.len() as f32 * 6.0 * s + 10.0 * s).max(40.0 * s);
            let ph = 18.0 * s;
            let pr = D2D_RECT_F {
                right: (thumb.right - scale_dip(4, dpi)) as f32,
                left: (thumb.right - scale_dip(4, dpi)) as f32 - pw,
                top: (thumb.top + scale_dip(4, dpi)) as f32,
                bottom: (thumb.top + scale_dip(4, dpi)) as f32 + ph,
            };
            let prr = D2D1_ROUNDED_RECT {
                rect: pr,
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            };
            rt.FillRoundedRectangle(&prr, &pill_bg);
            let tb = rt.CreateSolidColorBrush(&color(c.text, 0.92), None)?;
            rt.DrawText(
                &wide,
                &fmt,
                &pr,
                &tb,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        for (arrow, count) in [("↑", spec.overflow_above), ("↓", spec.overflow_below)] {
            if count == 0 {
                continue;
            }
            let ov = format!("{arrow}{count}");
            let ph = 18.0 * s;
            let y = if arrow == "↓" {
                thumb.bottom as f32 - ph - 4.0 * s
            } else if spec.showing_notice {
                44.0 * s
            } else {
                thumb.top as f32 + 4.0 * s
            };
            let ow: Vec<u16> = ov.encode_utf16().collect();
            let opw = (ow.len() as f32 * 6.8 * s + 10.0 * s).max(26.0 * s);
            let ox = ((thumb.left + thumb.right) as f32 - opw) * 0.5;
            let or = D2D_RECT_F {
                left: ox,
                top: y,
                right: ox + opw,
                bottom: y + ph,
            };
            let orr = D2D1_ROUNDED_RECT {
                rect: or,
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            };
            let ab = rt.CreateSolidColorBrush(&color(c.accent, 0.95), None)?;
            rt.FillRoundedRectangle(&orr, &pill_bg);
            rt.DrawRoundedRectangle(&orr, &ab, 1.0, None);
            rt.DrawText(
                &ow,
                &fmt,
                &or,
                &ab,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    // Bottom 6-icon row (100% pure vector icons — ZERO text!).
    let bar = input::toolbar_rect(w, h, dpi);
    let div = rt.CreateSolidColorBrush(&color(c.edge, 0.7), None)?;
    rt.DrawLine(
        D2D_POINT_2F {
            x: 1.0,
            y: bar.top as f32 + 0.5,
        },
        D2D_POINT_2F {
            x: w as f32 - 1.0,
            y: bar.top as f32 + 0.5,
        },
        &div,
        1.0,
        None,
    );
    let hover_bg = rt.CreateSolidColorBrush(&color(c.hot, 1.0), None)?;
    for &btn in CardButton::buttons(spec.text.is_some()) {
        let br = input::action_rect(w, h, dpi, btn, spec.text.is_some());
        let hot = spec.hot_hit == Some(CardHit::Button(btn));
        if hot {
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rc_f(br),
                    radiusX: 4.0 * s,
                    radiusY: 4.0 * s,
                },
                &hover_bg,
            );
        }
        let rgb = match (btn, hot, spec.delivered == Some(btn), spec.ocr_busy) {
            (_, _, true, _) => Feedback::Success.ink(theme),
            (CardButton::Ocr, _, _, true) => Feedback::Info.ink(theme),
            (CardButton::Delete, true, _, _) => Feedback::Danger.ink(theme),
            (_, true, _, _) => c.text,
            _ => c.muted,
        };
        let brush = rt.CreateSolidColorBrush(&color(rgb, 1.0), None)?;
        let cx = (br.left + br.right) as f32 * 0.5;
        let cy = (br.top + br.bottom) as f32 * 0.5;
        match btn {
            CardButton::Pin => icons::draw_pin(rt, factory, cx, cy, s, &brush),
            CardButton::PinEdit => icons::draw_pencil(rt, factory, cx, cy, s, &brush),
            CardButton::Ocr => icons::draw_ocr_scan(rt, factory, cx, cy, s, &brush),
            CardButton::Copy | CardButton::QuickSave if spec.delivered == Some(btn) => {
                icons::draw_check(rt, factory, cx, cy, s, &brush)
            }
            CardButton::Copy => icons::draw_copy_sheets(rt, factory, cx, cy, s, &brush),
            CardButton::QuickSave => icons::draw_quick_save(rt, factory, cx, cy, s, &brush),
            CardButton::Delete => icons::draw_delete_x(rt, factory, cx, cy, s, &brush),
        }
    }

    // Bottom 2px shared countdown bar.
    let prog_h = scale_dip(input::PROGRESS_H_DIP, dpi).max(2) as f32;
    let track = D2D_RECT_F {
        left: 2.0,
        top: h as f32 - prog_h - 1.0,
        right: w as f32 - 2.0,
        bottom: h as f32 - 1.0,
    };
    let track_bg = rt.CreateSolidColorBrush(&color(c.line, 1.0), None)?;
    rt.FillRectangle(&track, &track_bg);
    let frac = spec.remaining.clamp(0.0, 1.0);
    if frac > 0.0 {
        let fill = D2D_RECT_F {
            left: track.left,
            top: track.top,
            right: track.left + (track.right - track.left) * frac,
            bottom: track.bottom,
        };
        let accent = rt.CreateSolidColorBrush(&color(c.accent, 1.0), None)?;
        rt.FillRectangle(&fill, &accent);
    }

    rt.DrawRoundedRectangle(&outer, &border, if spec.selected { 1.5 } else { 1.0 }, None);
    rt.EndDraw(None, None).map_err(windows::core::Error::from)
}
