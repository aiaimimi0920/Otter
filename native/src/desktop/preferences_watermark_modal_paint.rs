//! Themed Watermark controls; preview card and swatches represent document content.
use super::{
    pin_layer_tree_paint::with_d2d,
    preferences_theme::*,
    preferences_watermark_modal_layout::{
        WHit, WLayout, WSlot, COLOR_PRESETS, INV_CHIPS, VIS_CHIPS,
    },
    preferences_watermark_modal_text::paint_tab_text,
};
use crate::{desktop::export::watermark::Settings as Mark, ui_text::text};
use otter_core::invisible_watermark::{Algorithm, Strength};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct2D::{Common::D2D_RECT_F, D2D1_ANTIALIAS_MODE_ALIASED},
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

pub(super) struct DetectView<'a> {
    pub(super) busy: bool,
    pub(super) status: &'a str,
    pub(super) meta: &'a str,
    pub(super) payload: &'a str,
    pub(super) ok: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_modal(
    hdc: HDC,
    local: RECT,
    dpi: u32,
    tab: u8,
    mark: &Mark,
    lay: &WLayout,
    hover: Option<WHit>,
    focused: Option<WSlot>,
    detect: &DetectView<'_>,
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

        for i in 0..3 {
            if let Some(rc) = lay.rect_of(WHit::Tab(i)) {
                let kind = if i == tab as usize {
                    BtnKind::TabActive
                } else {
                    BtnKind::TabIdle
                };
                draw_button_chrome(rt, rc, kind, hover == Some(WHit::Tab(i)), false, dpi);
            }
        }
        if let Some(crc) = lay.rect_of(WHit::Close) {
            let hot = hover == Some(WHit::Close);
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

        // Unified obsidian sheet
        fill_rr(rt, lay.sheet, pxf(dpi, 6.0), PANEL);
        let clip = D2D_RECT_F {
            left: (lay.sheet.left + 1) as f32,
            top: (lay.sheet.top + 1) as f32,
            right: (lay.sheet.right - 1) as f32,
            bottom: (lay.sheet.bottom - 1) as f32,
        };
        rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
        if let Some(prev) = lay.preview {
            fill_rect(rt, prev, PANEL_SUB);
            let card = preview_card_rect(prev, dpi);
            fill_stroke_rr(rt, card, pxf(dpi, 6.0), 0x161E2A, 0x2B3646, pxf(dpi, 1.0));
        }
        if let Some(dc) = lay.detect_card {
            fill_rect(rt, dc, PANEL_SUB);
            let out_rc = r(
                dc.left + px(dpi, 18),
                dc.top + px(dpi, 42),
                dc.right - px(dpi, 18),
                dc.bottom - px(dpi, 16),
            );
            fill_stroke_rr(rt, out_rc, pxf(dpi, 6.0), CONTROL, LINE, pxf(dpi, 1.0));
        }
        for (i, row) in lay.rows.iter().enumerate() {
            if i == 0 && lay.preview.is_none() {
                continue;
            }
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
        for ep in &lay.edits {
            let (b, bw) = if focused == Some(ep.slot) {
                (focus_color(), pxf(dpi, 1.6))
            } else {
                (LINE, pxf(dpi, 1.0))
            };
            fill_stroke_rr(rt, ep.box_rc, pxf(dpi, 6.0), field_color(), b, bw);
        }
        paint_tab_chrome_d2d(rt, tab, mark, lay, hover, detect, dpi);
        rt.PopAxisAlignedClip();
        stroke_rr(rt, lay.sheet, pxf(dpi, 6.0), LINE, pxf(dpi, 1.0));

        if let Some(rc) = lay.rect_of(WHit::Cancel) {
            draw_button_chrome(
                rt,
                rc,
                BtnKind::Secondary,
                hover == Some(WHit::Cancel),
                false,
                dpi,
            );
        }
        if let Some(rc) = lay.rect_of(WHit::Confirm) {
            draw_button_chrome(
                rt,
                rc,
                BtnKind::Primary,
                hover == Some(WHit::Confirm),
                false,
                dpi,
            );
        }
        stroke_rr(rt, local, pxf(dpi, 8.0), LINE, pxf(dpi, 1.0));
        let _ = rt.EndDraw(None, None);

        let tab_keys = [
            "preferences-wm-tab-vis",
            "preferences-wm-tab-inv",
            "preferences-wm-tab-det",
        ];
        for (i, key) in tab_keys.iter().enumerate() {
            if let Some(rc) = lay.rect_of(WHit::Tab(i)) {
                let active = i == tab as usize;
                let col = if active || hover == Some(WHit::Tab(i)) {
                    TEXT
                } else {
                    MUTED
                };
                draw_text(
                    mem,
                    if active { fonts.bold } else { fonts.body },
                    rc,
                    text(key),
                    col,
                    DT_CENTER,
                );
            }
        }
        paint_tab_text(mem, &fonts, tab, mark, lay, hover, detect, dpi);
        if let Some(rc) = lay.rect_of(WHit::Cancel) {
            draw_text(mem, fonts.body, rc, text("common-cancel"), TEXT, DT_CENTER);
        }
        if let Some(rc) = lay.rect_of(WHit::Confirm) {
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

pub(super) fn preview_card_rect(prev: RECT, dpi: u32) -> RECT {
    let cw = px(dpi, 420).min(prev.right - prev.left - px(dpi, 32));
    let ch = px(dpi, 108).min(prev.bottom - prev.top - px(dpi, 20));
    let left = (prev.left + prev.right - cw) / 2;
    let top = (prev.top + prev.bottom - ch) / 2;
    r(left, top, left + cw, top + ch)
}

unsafe fn paint_tab_chrome_d2d(
    rt: &windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget,
    tab: u8,
    mark: &Mark,
    lay: &WLayout,
    hover: Option<WHit>,
    detect: &DetectView<'_>,
    dpi: u32,
) {
    let hot = |h: WHit| hover == Some(h);
    match tab {
        0 => {
            if let Some(rc) = lay.rect_of(WHit::VisToggle) {
                draw_switch(rt, rc, mark.enabled, hot(WHit::VisToggle), false, dpi);
            }
            for i in 0..VIS_CHIPS.len() {
                if let Some(rc) = lay.rect_of(WHit::VisChip(i)) {
                    draw_button_chrome(rt, rc, BtnKind::Chip, hot(WHit::VisChip(i)), false, dpi);
                }
            }
            for i in 0..6 {
                if let Some(rc) = lay.rect_of(WHit::VisPos(i)) {
                    let kind = if mark.position as usize == i {
                        BtnKind::TabActive
                    } else {
                        BtnKind::Secondary
                    };
                    draw_button_chrome(rt, rc, kind, hot(WHit::VisPos(i)), false, dpi);
                }
            }
            for (i, &rgb) in COLOR_PRESETS.iter().enumerate() {
                if let Some(rc) = lay.rect_of(WHit::VisColorPreset(i)) {
                    let sel = mark.rgb == rgb;
                    let (b, bw) = if sel {
                        (focus_color(), pxf(dpi, 1.8))
                    } else if hot(WHit::VisColorPreset(i)) {
                        (LINE_HOT, pxf(dpi, 1.2))
                    } else {
                        (LINE, pxf(dpi, 1.0))
                    };
                    let radius = pxf(dpi, 5.0);
                    {
                        let _sample = Frame::literal();
                        fill_rr(rt, rc, radius, rgb);
                    }
                    stroke_rr(rt, rc, radius, b, bw);
                }
            }
            if let Some(rc) = lay.rect_of(WHit::VisColorCustom) {
                let b = if hot(WHit::VisColorCustom) {
                    focus_color()
                } else {
                    LINE_HOT
                };
                fill_stroke_rr(rt, rc, pxf(dpi, 5.0), CONTROL, b, pxf(dpi, 1.0));
                let ins = px(dpi, 4);
                let _sample = Frame::literal();
                fill_rr(
                    rt,
                    r(rc.left + ins, rc.top + ins, rc.right - ins, rc.bottom - ins),
                    pxf(dpi, 2.5),
                    mark.rgb,
                );
            }
        }
        1 => {
            if let Some(rc) = lay.rect_of(WHit::InvToggle) {
                draw_switch(
                    rt,
                    rc,
                    mark.invisible.enabled,
                    hot(WHit::InvToggle),
                    false,
                    dpi,
                );
            }
            for (i, alg) in [Algorithm::Dct, Algorithm::Dwt, Algorithm::Lsb]
                .iter()
                .enumerate()
            {
                if let Some(rc) = lay.rect_of(WHit::InvAlg(i)) {
                    let kind = if mark.invisible.algorithm == *alg {
                        BtnKind::TabActive
                    } else {
                        BtnKind::Secondary
                    };
                    draw_button_chrome(rt, rc, kind, hot(WHit::InvAlg(i)), false, dpi);
                }
            }
            let lsb = mark.invisible.algorithm == Algorithm::Lsb;
            for (i, st) in [Strength::Gentle, Strength::Standard, Strength::Robust]
                .iter()
                .enumerate()
            {
                if let Some(rc) = lay.rect_of(WHit::InvStr(i)) {
                    let kind = if !lsb && mark.invisible.strength == *st {
                        BtnKind::TabActive
                    } else {
                        BtnKind::Secondary
                    };
                    draw_button_chrome(rt, rc, kind, hot(WHit::InvStr(i)), lsb, dpi);
                }
            }
            for i in 0..INV_CHIPS.len() {
                if let Some(rc) = lay.rect_of(WHit::InvChip(i)) {
                    draw_button_chrome(rt, rc, BtnKind::Chip, hot(WHit::InvChip(i)), false, dpi);
                }
            }
        }
        _ => {
            if let Some(rc) = lay.rect_of(WHit::DetFile) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    hot(WHit::DetFile),
                    detect.busy,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(WHit::DetClip) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    hot(WHit::DetClip),
                    detect.busy,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(WHit::DetCopy) {
                let dis = detect.payload.is_empty();
                draw_button_chrome(rt, rc, BtnKind::Secondary, hot(WHit::DetCopy), dis, dpi);
            }
        }
    }
}
