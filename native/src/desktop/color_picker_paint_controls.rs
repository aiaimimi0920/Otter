//! Owner-draw buttons, split preview swatch, and hover-delete palette grid for the modern color inspector.
use super::*;
use crate::desktop::color_dialog::controls;
use windows::Win32::{
    Graphics::Direct2D::Common::D2D_POINT_2F,
    Graphics::Direct2D::D2D1_ELLIPSE,
    UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED},
    UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect},
};

pub(in crate::desktop::color_dialog) unsafe fn control(
    d: &Data,
    draw: &DRAWITEMSTRUCT,
) -> Result<()> {
    let id = draw.CtlID as i32;
    let r = draw.rcItem;
    let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
    let s = d.layout.dpi as f32 / 96.0;
    let focus = draw.itemState.0 & ODS_FOCUS.0 != 0;
    let mut cur_pt = POINT::default();
    let mut win_rc = RECT::default();
    let hot = GetCursorPos(&mut cur_pt).is_ok()
        && GetWindowRect(draw.hwndItem, &mut win_rc).is_ok()
        && cur_pt.x >= win_rc.left
        && cur_pt.x < win_rc.right
        && cur_pt.y >= win_rc.top
        && cur_pt.y < win_rc.bottom;
    let buf = Offscreen::new(draw.hDC, w, h)?;
    let out = buf.dc;
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    if id == controls::ID_PALETTE {
        paint_palette(d, out, local, s, focus)?;
        BitBlt(draw.hDC, r.left, r.top, w, h, Some(out), 0, 0, SRCCOPY)?;
        return Ok(());
    }

    let chrome = d.chrome();
    d.renderer.target.BindDC(out, &local)?;
    d.renderer.target.BeginDraw();
    d.renderer.target.Clear(Some(&d2d_color(chrome.panel, 1.0)));
    use neuro_mini_ui::theme::{Face, Graphite, Interaction};
    let state = if draw.itemState.0 & ODS_DISABLED.0 != 0 {
        Interaction::Disabled
    } else if draw.itemState.0 & ODS_SELECTED.0 != 0 {
        Interaction::Pressed
    } else if hot {
        Interaction::Hover
    } else {
        Interaction::Idle
    };
    let primary = d
        .theme()
        .unwrap_or(Graphite::Dark)
        .style(Face::Primary, state, focus);
    let fill_c = if id == controls::ID_APPLY {
        primary.fill
    } else if hot {
        chrome.hot
    } else {
        chrome.control
    };
    let brush = d
        .renderer
        .target
        .CreateSolidColorBrush(&d2d_color(fill_c, 1.0), None)?;
    let rr = rrect(local, 4.5 * s);
    d.renderer.target.FillRoundedRectangle(&rr, &brush);

    if id == controls::ID_PICK {
        brush.SetColor(&d2d_color(chrome.text, 1.0));
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
        for (ax, ay, bx, by, sw) in [
            (
                cx - 5.0 * s,
                cy + 5.0 * s,
                cx + 2.5 * s,
                cy - 2.5 * s,
                1.8 * s,
            ),
            (
                cx + 0.5 * s,
                cy - 4.5 * s,
                cx + 4.5 * s,
                cy - 0.5 * s,
                1.8 * s,
            ),
            (
                cx + 2.0 * s,
                cy - 3.0 * s,
                cx + 5.2 * s,
                cy - 6.2 * s,
                2.6 * s,
            ),
        ] {
            d.renderer.target.DrawLine(
                D2D_POINT_2F { x: ax, y: ay },
                D2D_POINT_2F { x: bx, y: by },
                &brush,
                sw,
                None,
            );
        }
    }
    let border_c = if id == controls::ID_APPLY {
        primary.focus.map_or(primary.edge, |ring| ring.0)
    } else if focus {
        chrome.accent
    } else {
        chrome.edge
    };
    brush.SetColor(&d2d_color(border_c, 1.0));
    d.renderer.target.DrawRoundedRectangle(&rr, &brush, s, None);
    d.renderer.target.EndDraw(None, None)?;

    if id == controls::ID_PREVIEW {
        let cur = d.value.get().rgba(d.layout.allow_alpha);
        let init = d.initial;
        let pad = (2.0 * s).round() as i32;
        let inner = RECT {
            left: pad,
            top: pad,
            right: (w - pad).max(3),
            bottom: (h - pad).max(3),
        };
        let (iw, ih) = (
            (inner.right - inner.left).max(2),
            (inner.bottom - inner.top).max(2),
        );
        blit_gradient(out, inner, iw, ih, |x, y| {
            pack_rgba_over_checker(if x < iw / 2 { init } else { cur }, x, y)
        })?;
    } else if id == controls::ID_MODE {
        draw_gdi_text(
            out,
            d.small_font,
            local,
            d.mode.get().label(),
            chrome.accent,
        );
    } else if id == controls::ID_CANCEL {
        draw_gdi_text(
            out,
            d.font,
            local,
            crate::ui_text::text("common-cancel"),
            chrome.text,
        );
    } else if id == controls::ID_APPLY {
        draw_gdi_text(
            out,
            d.font,
            local,
            crate::ui_text::text("common-apply"),
            primary.ink,
        );
    }

    BitBlt(draw.hDC, r.left, r.top, w, h, Some(out), 0, 0, SRCCOPY)?;
    Ok(())
}

unsafe fn paint_palette(d: &Data, dc: HDC, bounds: RECT, s: f32, focus: bool) -> Result<()> {
    let chrome = d.chrome();
    let lay = d.layout;
    let pal_px = lay.to_px(lay.palette_area());
    let colors = d.palette.borrow();
    let (hot, hot_del) = (d.hot_swatch.get(), d.hot_remove.get());

    d.renderer.target.BindDC(dc, &bounds)?;
    d.renderer.target.BeginDraw();
    d.renderer.target.Clear(Some(&d2d_color(chrome.panel, 1.0)));
    d.renderer.target.EndDraw(None, None)?;

    for i in 0..=colors.len() {
        let dip_r = lay.swatch(i, d.scroll.get());
        if dip_r.bottom <= lay.palette_area().top || dip_r.top >= lay.palette_area().bottom {
            continue;
        }
        let mut sr = lay.to_px(dip_r);
        sr.left -= pal_px.left;
        sr.right -= pal_px.left;
        sr.top -= pal_px.top;
        sr.bottom -= pal_px.top;

        if i < colors.len() {
            let c = colors[i];
            let inner = RECT {
                left: sr.left + 1,
                top: sr.top + 1,
                right: (sr.right - 1).max(sr.left + 2),
                bottom: (sr.bottom - 1).max(sr.top + 2),
            };
            blit_gradient(
                dc,
                inner,
                (inner.right - inner.left).max(1),
                (inner.bottom - inner.top).max(1),
                |x, y| pack_rgba_over_checker(c, x, y),
            )?;
        }

        d.renderer.target.BindDC(dc, &bounds)?;
        d.renderer.target.BeginDraw();
        let brush = d
            .renderer
            .target
            .CreateSolidColorBrush(&d2d_color(chrome.edge, 1.0), None)?;
        let rr = rrect(sr, 3.5 * s);
        if i == colors.len() {
            let is_hot = hot == Some(i);
            brush.SetColor(&d2d_color(
                if is_hot { chrome.hot } else { chrome.control },
                1.0,
            ));
            d.renderer.target.FillRoundedRectangle(&rr, &brush);
            brush.SetColor(&d2d_color(
                if is_hot { chrome.accent } else { chrome.edge },
                1.0,
            ));
            d.renderer.target.DrawRoundedRectangle(&rr, &brush, s, None);
            let (cx, cy) = (
                (sr.left + sr.right) as f32 * 0.5,
                (sr.top + sr.bottom) as f32 * 0.5,
            );
            brush.SetColor(&d2d_color(
                if is_hot { chrome.accent } else { chrome.muted },
                1.0,
            ));
            d.renderer.target.DrawLine(
                D2D_POINT_2F {
                    x: cx - 4.0 * s,
                    y: cy,
                },
                D2D_POINT_2F {
                    x: cx + 4.0 * s,
                    y: cy,
                },
                &brush,
                1.5 * s,
                None,
            );
            d.renderer.target.DrawLine(
                D2D_POINT_2F {
                    x: cx,
                    y: cy - 4.0 * s,
                },
                D2D_POINT_2F {
                    x: cx,
                    y: cy + 4.0 * s,
                },
                &brush,
                1.5 * s,
                None,
            );
        } else {
            let c = colors[i];
            if c.a == 0 {
                brush.SetColor(&d2d_color(chrome.danger, 1.0));
                d.renderer.target.DrawLine(
                    D2D_POINT_2F {
                        x: sr.left as f32 + 3.0 * s,
                        y: sr.bottom as f32 - 3.0 * s,
                    },
                    D2D_POINT_2F {
                        x: sr.right as f32 - 3.0 * s,
                        y: sr.top as f32 - 3.0 * s,
                    },
                    &brush,
                    1.8 * s,
                    None,
                );
            }
            let sel = d.selected.get() == Some(i) || hot == Some(i);
            brush.SetColor(&d2d_color(
                if sel { chrome.accent } else { chrome.edge },
                1.0,
            ));
            d.renderer.target.DrawRoundedRectangle(&rr, &brush, s, None);
            if hot == Some(i) && c.a != 0 {
                let mut del = lay.to_px(lay.swatch_remove(dip_r));
                del.left -= pal_px.left;
                del.right -= pal_px.left;
                del.top -= pal_px.top;
                del.bottom -= pal_px.top;
                let (cx, cy) = (
                    (del.left + del.right) as f32 * 0.5,
                    (del.top + del.bottom) as f32 * 0.5,
                );
                let ell = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 5.2 * s,
                    radiusY: 5.2 * s,
                };
                brush.SetColor(&d2d_color(chrome.control, 0.96));
                d.renderer.target.FillEllipse(&ell, &brush);
                brush.SetColor(&d2d_color(
                    if hot_del { chrome.danger } else { chrome.muted },
                    1.0,
                ));
                d.renderer.target.DrawEllipse(&ell, &brush, s, None);
                let arm = 2.1 * s;
                brush.SetColor(&d2d_color(
                    if hot_del { chrome.danger } else { chrome.text },
                    1.0,
                ));
                d.renderer.target.DrawLine(
                    D2D_POINT_2F {
                        x: cx - arm,
                        y: cy - arm,
                    },
                    D2D_POINT_2F {
                        x: cx + arm,
                        y: cy + arm,
                    },
                    &brush,
                    1.3 * s,
                    None,
                );
                d.renderer.target.DrawLine(
                    D2D_POINT_2F {
                        x: cx + arm,
                        y: cy - arm,
                    },
                    D2D_POINT_2F {
                        x: cx - arm,
                        y: cy + arm,
                    },
                    &brush,
                    1.3 * s,
                    None,
                );
            }
        }
        d.renderer.target.EndDraw(None, None)?;
    }
    if focus {
        d.renderer.target.BindDC(dc, &bounds)?;
        d.renderer.target.BeginDraw();
        let brush = d
            .renderer
            .target
            .CreateSolidColorBrush(&d2d_color(chrome.accent, 1.0), None)?;
        d.renderer
            .target
            .DrawRoundedRectangle(&rrect(bounds, 4.0 * s), &brush, s, None);
        d.renderer.target.EndDraw(None, None)?;
    }
    Ok(())
}
