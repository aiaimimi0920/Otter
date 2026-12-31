//! Themed Beautify controls and a color-faithful preview.
use super::{
    pin_layer_tree_paint::with_d2d,
    preferences_beautify_modal_layout::{
        header_short_label, ratio_label, MHit, MLayout, MSlot, GEOMETRY_LABEL_DIP, HEADERS, RATIOS,
    },
    preferences_beautify_modal_presets::{
        backdrop_colors, paint_gradient_rr, paint_preset_strip_d2d, paint_preset_strip_text,
        paint_preview_d2d, rgb_hex,
    },
    preferences_theme::*,
};
use crate::{
    app_settings_document::{BeautifyPresets, BeautifySavedTemplate, BACKGROUNDS},
    ui_text::text,
};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, SelectObject,
    DT_CENTER, DT_LEFT, DT_RIGHT, HDC, HGDIOBJ, SRCCOPY,
};

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_modal(
    hdc: HDC,
    local: RECT,
    dpi: u32,
    tpl: &BeautifySavedTemplate,
    presets: &BeautifyPresets,
    auto_balance: bool,
    lay: &MLayout,
    hover: Option<MHit>,
    key_hit: Option<MHit>,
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
        paint_preset_strip_d2d(rt, lay, presets, hover, dpi);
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
        if let Some(rc) = lay.rect_of(MHit::AutoBalance) {
            let kind = if auto_balance {
                BtnKind::Choice
            } else {
                BtnKind::Secondary
            };
            draw_button_chrome(rt, rc, kind, hover == Some(MHit::AutoBalance), false, dpi);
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
                let border = if hover == Some(hit) {
                    focus_color()
                } else {
                    LINE_HOT
                };
                let radius = pxf(dpi, 5.0);
                {
                    let _sample = Frame::literal();
                    fill_rr(rt, rc, radius, rgb_hex(tpl.colors[ci]));
                }
                stroke_rr(rt, rc, radius, border, pxf(dpi, 1.2));
            }
        }
        for (i, &rat) in RATIOS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Ratio(i)) {
                let kind = if tpl.ratio == rat {
                    BtnKind::Choice
                } else {
                    BtnKind::Secondary
                };
                draw_button_chrome(rt, rc, kind, hover == Some(MHit::Ratio(i)), false, dpi);
            }
        }
        for (i, &hdr) in HEADERS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Header(i)) {
                let kind = if tpl.header == hdr {
                    BtnKind::Choice
                } else {
                    BtnKind::Secondary
                };
                draw_button_chrome(rt, rc, kind, hover == Some(MHit::Header(i)), false, dpi);
            }
        }
        for &(slot, box_rc, _) in &lay.edit_boxes {
            let (b, bw) = if focused == Some(slot) {
                (focus_color(), pxf(dpi, 1.6))
            } else {
                (LINE, pxf(dpi, 1.0))
            };
            fill_stroke_rr(rt, box_rc, pxf(dpi, 6.0), field_color(), b, bw);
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
        if let Some(rc) = key_hit.and_then(|hit| lay.rect_of(hit)) {
            super::preferences_focus::paint_ring(rt, rc, dpi);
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
        paint_preset_strip_text(mem, &fonts, lay, presets, hover);
        if let Some(rc) = lay.rect_of(MHit::AutoBalance) {
            let col = sheet_ink(auto_balance, hover == Some(MHit::AutoBalance));
            draw_text(
                mem,
                fonts.small,
                rc,
                text("beautify-auto-balance"),
                col,
                DT_CENTER,
            );
        }
        let in_l = lay.sheet.left + px(dpi, 18);
        let labels = [
            ("preferences-beautify-enable-short", 200),
            ("preferences-beautify-bg", 110),
            ("preferences-beautify-ratio", 140),
            ("preferences-beautify-header", 140),
            ("preferences-beautify-geometry", GEOMETRY_LABEL_DIP),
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
                let col = sheet_ink(tpl.ratio == rat, hover == Some(MHit::Ratio(i)));
                draw_text(mem, fonts.small, rc, ratio_label(rat), col, DT_CENTER);
            }
        }
        for (i, &hdr) in HEADERS.iter().enumerate() {
            if let Some(rc) = lay.rect_of(MHit::Header(i)) {
                let col = sheet_ink(tpl.header == hdr, hover == Some(MHit::Header(i)));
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
                text("common-ok"),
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
        (focus_color(), pxf(dpi, 1.8))
    } else if hot {
        (LINE_HOT, pxf(dpi, 1.2))
    } else {
        (LINE, pxf(dpi, 1.0))
    };
    stroke_rr(rt, rc, rad, border, bw);
}
