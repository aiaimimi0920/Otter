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
    let mut cur_pt = POINT::default();
    let mut win_rc = RECT::default();
    let hot = GetCursorPos(&mut cur_pt).is_ok()
        && GetWindowRect(draw.hwndItem, &mut win_rc).is_ok()
        && cur_pt.x >= win_rc.left
        && cur_pt.x < win_rc.right
        && cur_pt.y >= win_rc.top
        && cur_pt.y < win_rc.bottom;
    control_with_hover(d, draw, hot)
}

pub(in crate::desktop::color_dialog) unsafe fn control_with_hover(
    d: &Data,
    draw: &DRAWITEMSTRUCT,
    hot: bool,
) -> Result<()> {
    let id = draw.CtlID as i32;
    let r = draw.rcItem;
    let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
    let s = d.layout.dpi as f32 / 96.0;
    let focus = draw.itemState.0 & ODS_FOCUS.0 != 0;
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
    use neuro_mini_ui::theme::{Face, Interaction};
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
        .unwrap_or_else(crate::desktop::strip_theme::current)
        .style(Face::Primary, state, focus);
    render_frame::draw(&d.renderer.target, || {
        d.renderer.target.Clear(Some(&d2d_color(chrome.panel, 1.0)));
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
            gradient(
                &d.renderer.target,
                &rrect(inner, 2.5 * s),
                iw,
                ih,
                |x, y| pack_rgba_over_checker(if x < iw / 2 { init } else { cur }, x, y),
            )?;
        }
        Ok(())
    })?;
    if id == controls::ID_MODE {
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
            if matches!(state, Interaction::Disabled) {
                primary.ink
            } else {
                0x10150e
            },
        );
    }

    BitBlt(draw.hDC, r.left, r.top, w, h, Some(out), 0, 0, SRCCOPY)?;
    Ok(())
}

unsafe fn paint_palette(d: &Data, dc: HDC, bounds: RECT, s: f32, focus: bool) -> Result<()> {
    d.renderer.target.BindDC(dc, &bounds)?;
    render_frame::draw(&d.renderer.target, || paint_cells(d, s, focus))
}

unsafe fn paint_cells(d: &Data, s: f32, focus: bool) -> Result<()> {
    let chrome = d.chrome();
    let lay = d.layout;
    let pal_px = lay.to_px(lay.palette_area());
    let colors = d.palette.borrow();
    let (hot, hot_del) = (d.hot_swatch.get(), d.hot_remove.get());

    d.renderer.target.Clear(Some(&d2d_color(chrome.panel, 1.0)));
    let brush = d
        .renderer
        .target
        .CreateSolidColorBrush(&d2d_color(chrome.edge, 1.0), None)?;
    let cursor = controls::palette::cursor(d);

    for i in Layout::first_row(d.scroll.get())..=colors.len() {
        let dip_r = lay.swatch(i, d.scroll.get());
        if dip_r.top >= lay.palette_area().bottom {
            break;
        }
        if dip_r.bottom <= lay.palette_area().top {
            continue;
        }
        let mut sr = lay.to_px(dip_r);
        sr.left -= pal_px.left;
        sr.right -= pal_px.left;
        sr.top -= pal_px.top;
        sr.bottom -= pal_px.top;

        let rr = rrect(sr, 3.5 * s);
        let focused = focus && cursor == i;
        let line = if focused { 2.0 * s } else { s };
        if i == colors.len() {
            let is_hot = focused || hot == Some(i);
            brush.SetColor(&d2d_color(
                if is_hot { chrome.hot } else { chrome.control },
                1.0,
            ));
            d.renderer.target.FillRoundedRectangle(&rr, &brush);
            brush.SetColor(&d2d_color(
                if is_hot { chrome.accent } else { chrome.edge },
                1.0,
            ));
            d.renderer
                .target
                .DrawRoundedRectangle(&rr, &brush, line, None);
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
            if c.a == 255 {
                brush.SetColor(&d2d_color(pack_rgba_over_checker(c, 0, 0), 1.0));
                d.renderer.target.FillRoundedRectangle(&rr, &brush);
            } else {
                gradient(
                    &d.renderer.target,
                    &rr,
                    dip_r.right - dip_r.left,
                    dip_r.bottom - dip_r.top,
                    |x, y| pack_rgba_over_checker(c, x, y),
                )?;
            }
            if c.a == 0 {
                let _clip = render_frame::Clip::push(
                    &d.renderer.target,
                    &D2D_RECT_F {
                        left: sr.left as f32 + 2.0 * s,
                        top: sr.top as f32 + 2.0 * s,
                        right: sr.right as f32 - 2.0 * s,
                        bottom: sr.bottom as f32 - 2.0 * s,
                    },
                );
                brush.SetColor(&d2d_color(chrome.danger, 1.0));
                d.renderer.target.DrawLine(
                    D2D_POINT_2F {
                        x: sr.left as f32 + 3.0 * s,
                        y: sr.bottom as f32 - 3.0 * s,
                    },
                    D2D_POINT_2F {
                        x: sr.right as f32 - 3.0 * s,
                        y: sr.top as f32 + 3.0 * s,
                    },
                    &brush,
                    1.8 * s,
                    None,
                );
            }
            let sel = focused || d.selected.get() == Some(i) || hot == Some(i);
            brush.SetColor(&d2d_color(
                if sel { chrome.accent } else { chrome.edge },
                1.0,
            ));
            d.renderer
                .target
                .DrawRoundedRectangle(&rr, &brush, line, None);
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
                    radiusX: ((del.right - del.left) as f32 - s) * 0.5,
                    radiusY: ((del.bottom - del.top) as f32 - s) * 0.5,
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
    }
    Ok(())
}
