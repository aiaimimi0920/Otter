//! Direct2D + ClearType compositor and live mini-preview renderer for `Otter.PrefsBeautifyModal`,
//! matching `Otter.PreferencesWindow`'s unified `#0E1218` obsidian sheet and `#D9FF38` lime tokens.
use super::{
    pin_layer_tree_paint::with_d2d,
    preferences_beautify_modal_layout::{
        header_short_label, ratio_label, MHit, MLayout, MSlot, HEADERS, RATIOS,
    },
    preferences_theme::*,
};
use crate::{
    app_settings_document::{
        BeautifySavedTemplate, SavedHeader, SavedRatio, BACKGROUNDS, MAX_PADDING, MAX_RADIUS,
    },
    desktop::export::source_resolution::beautify::Settings as BeautifyStyle,
    ui_text::text,
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct2D::{Common::*, *},
        Gdi::*,
    },
};

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn rgb_hex(c: [u8; 3]) -> u32 {
    (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2])
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_modal(
    hdc: HDC,
    local: RECT,
    dpi: u32,
    tpl: &BeautifySavedTemplate,
    lay: &MLayout,
    hover: Option<MHit>,
    focused: Option<MSlot>,
    error: &str,
) {
    let (w, h) = (local.right, local.bottom);
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    let fonts = Fonts::create(dpi);

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        rt.BeginDraw();
        fill_rect(rt, local, SURFACE);
        let hy = lay.header.bottom as f32 - 0.5;
        let fy = lay.footer.top as f32 + 0.5;
        draw_line(rt, 0.0, hy, w as f32, hy, DIVIDER, 1.0);
        draw_line(rt, 0.0, fy, w as f32, fy, DIVIDER, 1.0);
        draw_button_chrome(rt, lay.title_pill, BtnKind::TabActive, false, false, dpi);
        if let Some(crc) = lay.rect_of(MHit::Close) {
            let hot = hover == Some(MHit::Close);
            if hot {
                fill_rr(rt, crc, pxf(dpi, 6.0), CONTROL_HOVER);
            }
            let cx = (crc.left + crc.right) as f32 * 0.5;
            let cy = (crc.top + crc.bottom) as f32 * 0.5;
            draw_close_x(
                rt,
                cx,
                cy,
                pxf(dpi, 4.5),
                if hot { TEXT } else { MUTED },
                dpi,
            );
        }

        // Single unified obsidian sheet containing preview top-band + 5 crisp control rows
        fill_rr(rt, lay.sheet, pxf(dpi, 6.0), PANEL);
        let clip = D2D_RECT_F {
            left: (lay.sheet.left + 1) as f32,
            top: (lay.sheet.top + 1) as f32,
            right: (lay.sheet.right - 1) as f32,
            bottom: (lay.sheet.bottom - 1) as f32,
        };
        rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
        fill_rect(rt, lay.preview, PANEL_SUB);
        paint_preview_d2d(rt, lay.preview, tpl, dpi);
        for row in &lay.rows {
            let ry = row.top as f32 + 0.5;
            draw_line(
                rt,
                lay.sheet.left as f32 + 1.0,
                ry,
                lay.sheet.right as f32 - 1.0,
                ry,
                DIVIDER,
                1.0,
            );
        }
        if let Some(rc) = lay.rect_of(MHit::Enable) {
            draw_switch(rt, rc, tpl.enabled, hover == Some(MHit::Enable), false, dpi);
        }
        for (i, &id) in BACKGROUNDS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::BgSwatch(i)) {
                paint_bg_swatch(
                    rt,
                    rc,
                    id,
                    tpl.colors,
                    tpl.background == id,
                    hover == Some(MHit::BgSwatch(i)),
                    dpi,
                );
            }
        }
        if let Some(sep_x) = lay.custom_sep_x {
            let top = (lay.rows[1].top + px(dpi, 13)) as f32;
            let bot = (lay.rows[1].bottom - px(dpi, 13)) as f32;
            draw_line(
                rt,
                sep_x as f32 + 0.5,
                top,
                sep_x as f32 + 0.5,
                bot,
                DIVIDER,
                1.0,
            );
        }
        for (hit, ci) in [(MHit::ColorA, 0), (MHit::ColorB, 1)] {
            if let Some(rc) = lay.rect_of(hit) {
                let border = if hover == Some(hit) { SIGNAL } else { LINE_HOT };
                fill_stroke_rr(
                    rt,
                    rc,
                    pxf(dpi, 5.0),
                    rgb_hex(tpl.colors[ci]),
                    border,
                    pxf(dpi, 1.2),
                );
            }
        }
        for (i, &rat) in RATIOS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Ratio(i)) {
                let kind = if tpl.ratio == rat {
                    BtnKind::TabActive
                } else {
                    BtnKind::Secondary
                };
                draw_button_chrome(rt, rc, kind, hover == Some(MHit::Ratio(i)), false, dpi);
            }
        }
        for (i, &hdr) in HEADERS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Header(i)) {
                let kind = if tpl.header == hdr {
                    BtnKind::TabActive
                } else {
                    BtnKind::Secondary
                };
                draw_button_chrome(rt, rc, kind, hover == Some(MHit::Header(i)), false, dpi);
            }
        }
        for &(slot, box_rc, _) in &lay.edit_boxes {
            let (b, bw) = if focused == Some(slot) {
                (SIGNAL, pxf(dpi, 1.6))
            } else {
                (LINE, pxf(dpi, 1.0))
            };
            fill_stroke_rr(rt, box_rc, pxf(dpi, 6.0), CONTROL, b, bw);
        }
        rt.PopAxisAlignedClip();
        stroke_rr(rt, lay.sheet, pxf(dpi, 6.0), LINE, pxf(dpi, 1.0));

        if let Some(rc) = lay.rect_of(MHit::Cancel) {
            draw_button_chrome(
                rt,
                rc,
                BtnKind::Secondary,
                hover == Some(MHit::Cancel),
                false,
                dpi,
            );
        }
        if let Some(rc) = lay.rect_of(MHit::Confirm) {
            draw_button_chrome(
                rt,
                rc,
                BtnKind::Primary,
                hover == Some(MHit::Confirm),
                false,
                dpi,
            );
        }
        stroke_rr(rt, local, pxf(dpi, 8.0), LINE, pxf(dpi, 1.0));
        let _ = rt.EndDraw(None, None);

        draw_text(
            mem,
            fonts.bold,
            lay.title_pill,
            text("preferences-beautify-modal-title"),
            TEXT,
            DT_CENTER,
        );
        let in_l = lay.sheet.left + px(dpi, 18);
        let labels = [
            ("preferences-beautify-enable-short", 200),
            ("preferences-beautify-bg", 110),
            ("preferences-beautify-ratio", 140),
            ("preferences-beautify-header", 140),
            ("preferences-beautify-geometry", 110),
        ];
        for (i, (key, max_w)) in labels.iter().enumerate() {
            let tr = r(
                in_l,
                lay.rows[i].top,
                in_l + px(dpi, *max_w),
                lay.rows[i].bottom,
            );
            draw_text(mem, fonts.body, tr, text(key), TEXT, DT_LEFT);
        }
        for (i, &rat) in RATIOS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Ratio(i)) {
                let col = if tpl.ratio == rat || hover == Some(MHit::Ratio(i)) {
                    TEXT
                } else {
                    MUTED
                };
                draw_text(mem, fonts.small, rc, ratio_label(rat), col, DT_CENTER);
            }
        }
        for (i, &hdr) in HEADERS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Header(i)) {
                let col = if tpl.header == hdr || hover == Some(MHit::Header(i)) {
                    TEXT
                } else {
                    MUTED
                };
                draw_text(
                    mem,
                    fonts.small,
                    rc,
                    header_short_label(hdr),
                    col,
                    DT_CENTER,
                );
            }
        }
        let field_keys = [
            "preferences-beautify-pad",
            "preferences-beautify-rad",
            "preferences-beautify-shadow",
        ];
        for (i, key) in field_keys.iter().enumerate() {
            let b = lay.edit_boxes[i].1;
            let lr = r(b.left - px(dpi, 50), b.top, b.left - px(dpi, 6), b.bottom);
            draw_text(mem, fonts.small, lr, text(key), MUTED, DT_RIGHT);
        }
        if let Some(rc) = lay.rect_of(MHit::Cancel) {
            draw_text(mem, fonts.body, rc, text("common-cancel"), TEXT, DT_CENTER);
        }
        if let Some(rc) = lay.rect_of(MHit::Confirm) {
            draw_text(
                mem,
                fonts.bold,
                rc,
                text("preferences-save"),
                ON_PRIMARY,
                DT_CENTER,
            );
        }
        if !error.is_empty() {
            let er = r(
                px(dpi, 20),
                lay.footer.top,
                w - px(dpi, 196),
                lay.footer.bottom,
            );
            draw_text(mem, fonts.small, er, error, DANGER, DT_LEFT);
        }
    });

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
}

unsafe fn paint_bg_swatch(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    id: &str,
    custom: [[u8; 3]; 2],
    selected: bool,
    hot: bool,
    dpi: u32,
) {
    let rad = pxf(dpi, 5.0);
    if id == "transparent" {
        fill_rr(rt, rc, rad, 0x1A2029);
        let mid_x = (rc.left + rc.right) / 2;
        let mid_y = (rc.top + rc.bottom) / 2;
        fill_rect(rt, r(rc.left + 2, rc.top + 2, mid_x, mid_y), 0x333D4B);
        fill_rect(rt, r(mid_x, mid_y, rc.right - 2, rc.bottom - 2), 0x333D4B);
    } else {
        let (c0, c1) = backdrop_colors(id, custom);
        paint_gradient_rr(rt, rc, rad, c0, c1);
    }
    let (border, bw) = if selected {
        (SIGNAL, pxf(dpi, 1.8))
    } else if hot {
        (LINE_HOT, pxf(dpi, 1.2))
    } else {
        (LINE, pxf(dpi, 1.0))
    };
    stroke_rr(rt, rc, rad, border, bw);
}

fn backdrop_colors(id: &str, custom: [[u8; 3]; 2]) -> ([u8; 3], [u8; 3]) {
    if id == "custom" {
        (custom[0], custom[1])
    } else if id == "adaptive" {
        ([40, 108, 152], [22, 48, 76])
    } else {
        BeautifyStyle::preset_colors(id)
    }
}

unsafe fn paint_gradient_rr(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    rad: f32,
    c0: [u8; 3],
    c1: [u8; 3],
) {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: d2d_color(rgb_hex(c0), 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: d2d_color(rgb_hex(c1), 1.0),
        },
    ];
    let Ok(sc) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    else {
        return;
    };
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: rc.left as f32,
            y: rc.top as f32,
        },
        endPoint: D2D_POINT_2F {
            x: rc.right as f32,
            y: rc.bottom as f32,
        },
    };
    if let Ok(brush) = rt.CreateLinearGradientBrush(&props, None, &sc) {
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(rc),
            radiusX: rad,
            radiusY: rad,
        };
        rt.FillRoundedRectangle(&rr, &brush);
    }
}

unsafe fn paint_preview_d2d(
    rt: &ID2D1DCRenderTarget,
    box_rc: RECT,
    tpl: &BeautifySavedTemplate,
    dpi: u32,
) {
    let avail_w = (box_rc.right - box_rc.left - px(dpi, 36)).max(40) as f32;
    let avail_h = (box_rc.bottom - box_rc.top - px(dpi, 22)).max(40) as f32;
    let aspect = match tpl.ratio {
        SavedRatio::Auto | SavedRatio::Landscape => 16.0 / 9.0,
        SavedRatio::Classic => 4.0 / 3.0,
        SavedRatio::Square => 1.0,
        SavedRatio::Portrait => 9.0 / 16.0,
    };
    let (fw, fh) = if avail_w / avail_h > aspect {
        (avail_h * aspect, avail_h)
    } else {
        (avail_w, avail_w / aspect)
    };
    let fx = (box_rc.left + box_rc.right) as f32 * 0.5 - fw * 0.5;
    let fy = (box_rc.top + box_rc.bottom) as f32 * 0.5 - fh * 0.5;
    let frame = r(fx as i32, fy as i32, (fx + fw) as i32, (fy + fh) as i32);

    if !tpl.enabled {
        fill_stroke_rr(rt, frame, pxf(dpi, 5.0), CONTROL, LINE, pxf(dpi, 1.0));
        return;
    }
    if tpl.background == "transparent" {
        fill_rr(rt, frame, pxf(dpi, 5.0), 0x1A2029);
        let cell = px(dpi, 10).max(4);
        let (mut cy, mut row) = (frame.top, 0);
        while cy < frame.bottom {
            let (mut cx, mut col) = (frame.left, row);
            while cx < frame.right {
                if col % 2 == 0 {
                    fill_rect(
                        rt,
                        r(
                            cx,
                            cy,
                            (cx + cell).min(frame.right),
                            (cy + cell).min(frame.bottom),
                        ),
                        0x262E3A,
                    );
                }
                cx += cell;
                col += 1;
            }
            cy += cell;
            row += 1;
        }
    } else {
        let (c0, c1) = backdrop_colors(&tpl.background, tpl.colors);
        paint_gradient_rr(rt, frame, pxf(dpi, 5.0), c0, c1);
    }

    let pad_ratio = (tpl.padding as f32 / MAX_PADDING as f32).clamp(0.0, 1.0);
    let ix = (fw * (0.06 + 0.24 * pad_ratio)) as i32;
    let iy = (fh * (0.08 + 0.24 * pad_ratio)) as i32;
    let card = r(
        (frame.left + ix).min(frame.right - 16),
        (frame.top + iy).min(frame.bottom - 14),
        (frame.right - ix).max(frame.left + 16),
        (frame.bottom - iy).max(frame.top + 14),
    );
    let max_r = (card.bottom - card.top) as f32 * 0.45;
    let rad = ((tpl.radius as f32 / MAX_RADIUS as f32) * pxf(dpi, 12.0)).min(max_r);
    if tpl.strength > 0 {
        let off = px(dpi, 2 + (tpl.strength as i32) / 25);
        let alpha = 0.14 + (tpl.strength as f32 / 100.0) * 0.38;
        if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(0x000000, alpha), None) {
            let sr = r(
                card.left + off / 2,
                card.top + off,
                card.right + off / 2,
                card.bottom + off,
            );
            let rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(sr),
                radiusX: rad,
                radiusY: rad,
            };
            rt.FillRoundedRectangle(&rr, &b);
        }
    }
    fill_stroke_rr(rt, card, rad, 0x111720, 0x334050, pxf(dpi, 1.0));
    paint_card_header(rt, card, tpl.header, dpi);
}

unsafe fn paint_card_header(rt: &ID2D1DCRenderTarget, card: RECT, header: SavedHeader, dpi: u32) {
    if header == SavedHeader::None {
        return;
    }
    let hh = px(dpi, 13).min((card.bottom - card.top) / 3);
    let hbar = r(card.left + 1, card.top + 1, card.right - 1, card.top + hh);
    fill_rect(rt, hbar, 0x1B2330);
    let cy = (hbar.top + hbar.bottom) as f32 * 0.5;
    if header == SavedHeader::Mac {
        let rd = pxf(dpi, 2.2);
        for (i, hex) in [0xFF5F57u32, 0xFEBC2E, 0x28C840].iter().enumerate() {
            if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(*hex, 1.0), None) {
                let pt = D2D_POINT_2F {
                    x: hbar.left as f32 + pxf(dpi, 7.0 + i as f32 * 7.0),
                    y: cy,
                };
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt,
                        radiusX: rd,
                        radiusY: rd,
                    },
                    &b,
                );
            }
        }
    } else {
        let x0 = hbar.right as f32 - pxf(dpi, 22.0);
        let x1 = hbar.right as f32 - pxf(dpi, 16.0);
        draw_line(rt, x0, cy, x1, cy, MUTED, 1.0);
        draw_close_x(
            rt,
            hbar.right as f32 - pxf(dpi, 8.0),
            cy,
            pxf(dpi, 2.5),
            MUTED,
            dpi,
        );
    }
}
