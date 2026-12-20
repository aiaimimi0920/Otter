//! ClearType text layer and live visible-watermark preview for `Otter.PrefsWatermarkModal`.
use super::{
    pin_layer_tree_paint::gdi_rgb,
    preferences_theme::*,
    preferences_watermark_modal_layout::{
        WHit, WLayout, WSlot, ALG_KEYS, INV_CHIPS, POS_KEYS, STR_KEYS, VIS_CHIPS,
    },
    preferences_watermark_modal_paint::{preview_card_rect, DetectView},
};
use crate::{desktop::export::watermark::Settings as Mark, ui_text::text};
use otter_core::invisible_watermark::{Algorithm, Strength};
use windows::{
    core::w,
    Win32::{Foundation::RECT, Graphics::Gdi::*},
};

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn blend_hex(fg: u32, bg: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.05, 1.0);
    let mix = |shift: u32| -> u32 {
        let f = ((fg >> shift) & 0xff) as f32;
        let b = ((bg >> shift) & 0xff) as f32;
        ((f * a + b * (1.0 - a)).round() as u32).min(255)
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn resolve_preview_pattern(pattern: &str) -> String {
    let out = pattern
        .replace("{date}", "2026-12-20")
        .replace("{time}", "21:55")
        .replace("{timestamp}", "20261220_2155")
        .replace("{sourceApp}", "Otter")
        .replace("{width}", "1920")
        .replace("{height}", "1080");
    if out.trim().is_empty() {
        "Otter".into()
    } else {
        out
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_tab_text(
    dc: HDC,
    fonts: &Fonts,
    tab: u8,
    mark: &Mark,
    lay: &WLayout,
    hover: Option<WHit>,
    detect: &DetectView<'_>,
    dpi: u32,
) {
    let in_l = lay.sheet.left + px(dpi, 18);
    let title = |row: RECT, key: &str| {
        draw_text(
            dc,
            fonts.body,
            r(in_l, row.top, in_l + px(dpi, 140), row.bottom),
            text(key),
            TEXT,
            DT_LEFT,
        );
    };
    let field_lbl = |slot: WSlot, w_dip: i32, key: &str| {
        if let Some(b) = lay.edit_of(slot) {
            draw_text(
                dc,
                fonts.small,
                r(
                    b.left - px(dpi, w_dip),
                    b.top,
                    b.left - px(dpi, 6),
                    b.bottom,
                ),
                text(key),
                MUTED,
                DT_RIGHT,
            );
        }
    };
    match tab {
        0 => {
            if let Some(prev) = lay.preview {
                paint_visible_watermark_preview(dc, preview_card_rect(prev, dpi), mark, dpi);
            }
            if lay.rows.len() >= 4 {
                title(lay.rows[0], "preferences-wm-vis-enable");
                title(lay.rows[1], "preferences-wm-pattern");
                title(lay.rows[2], "watermark-position");
                title(lay.rows[3], "preferences-wm-text-style");
            }
            if lay.rows.len() >= 5 {
                title(lay.rows[4], "preferences-wm-tile-spacing");
                field_lbl(WSlot::VisAngle, 44, "preferences-wm-angle-short");
                field_lbl(WSlot::VisStepX, 44, "preferences-wm-step-x");
                field_lbl(WSlot::VisStepY, 44, "preferences-wm-step-y");
            }
            field_lbl(WSlot::VisSize, 42, "preferences-wm-size");
            field_lbl(WSlot::VisOpacity, 58, "preferences-wm-opacity-pct");
            for (i, chip) in VIS_CHIPS.iter().enumerate() {
                if let Some(rc) = lay.rect_of(WHit::VisChip(i)) {
                    draw_text(dc, fonts.mono_sm, rc, chip, TEXT, DT_CENTER);
                }
            }
            for (i, key) in POS_KEYS.iter().enumerate() {
                if let Some(rc) = lay.rect_of(WHit::VisPos(i)) {
                    let col = if mark.position as usize == i || hover == Some(WHit::VisPos(i)) {
                        TEXT
                    } else {
                        MUTED
                    };
                    draw_text(dc, fonts.small, rc, text(key), col, DT_CENTER);
                }
            }
        }
        1 => {
            if lay.rows.len() >= 5 {
                title(lay.rows[0], "watermark-invisible-switch");
                title(lay.rows[1], "watermark-alg-label");
                title(lay.rows[2], "watermark-iwm-strength");
                title(lay.rows[3], "watermark-iwm-payload");
                title(lay.rows[4], "watermark-iwm-key");
            }
            for (i, (key, alg)) in ALG_KEYS
                .iter()
                .zip([Algorithm::Dct, Algorithm::Dwt, Algorithm::Lsb])
                .enumerate()
            {
                if let Some(rc) = lay.rect_of(WHit::InvAlg(i)) {
                    let col = if mark.invisible.algorithm == alg || hover == Some(WHit::InvAlg(i)) {
                        TEXT
                    } else {
                        MUTED
                    };
                    draw_text(dc, fonts.small, rc, text(key), col, DT_CENTER);
                }
            }
            let lsb = mark.invisible.algorithm == Algorithm::Lsb;
            for (i, (key, st)) in STR_KEYS
                .iter()
                .zip([Strength::Gentle, Strength::Standard, Strength::Robust])
                .enumerate()
            {
                if let Some(rc) = lay.rect_of(WHit::InvStr(i)) {
                    let col = if lsb {
                        DISABLED
                    } else if mark.invisible.strength == st || hover == Some(WHit::InvStr(i)) {
                        TEXT
                    } else {
                        MUTED
                    };
                    draw_text(dc, fonts.small, rc, text(key), col, DT_CENTER);
                }
            }
            for (i, chip) in INV_CHIPS.iter().enumerate() {
                if let Some(rc) = lay.rect_of(WHit::InvChip(i)) {
                    draw_text(dc, fonts.mono_sm, rc, chip, TEXT, DT_CENTER);
                }
            }
        }
        _ => {
            if lay.rows.len() >= 2 {
                title(lay.rows[0], "watermark-iwm-key");
                title(lay.rows[1], "preferences-wm-det-source");
            }
            let c_btn = if detect.busy { DISABLED } else { TEXT };
            if let Some(rc) = lay.rect_of(WHit::DetFile) {
                draw_text(
                    dc,
                    fonts.body,
                    rc,
                    text("watermark-detect-file"),
                    c_btn,
                    DT_CENTER,
                );
            }
            if let Some(rc) = lay.rect_of(WHit::DetClip) {
                draw_text(
                    dc,
                    fonts.body,
                    rc,
                    text("watermark-detect-clipboard"),
                    c_btn,
                    DT_CENTER,
                );
            }
            if let Some(rc) = lay.rect_of(WHit::DetCopy) {
                let col = if detect.payload.is_empty() {
                    DISABLED
                } else {
                    TEXT
                };
                draw_text(
                    dc,
                    fonts.body,
                    rc,
                    text("watermark-detect-copy"),
                    col,
                    DT_CENTER,
                );
            }
            if let Some(card) = lay.detect_card {
                let st_rc = r(
                    card.left + px(dpi, 18),
                    card.top + px(dpi, 10),
                    card.right - px(dpi, 18),
                    card.top + px(dpi, 36),
                );
                let st_col = if detect.ok { SIGNAL } else { MUTED };
                let st_line = if detect.meta.is_empty() {
                    detect.status.to_owned()
                } else {
                    format!("{} · {}", detect.status, detect.meta)
                };
                draw_text(dc, fonts.small, st_rc, &st_line, st_col, DT_LEFT);
                let out_rc = r(
                    card.left + px(dpi, 30),
                    card.top + px(dpi, 54),
                    card.right - px(dpi, 30),
                    card.bottom - px(dpi, 28),
                );
                let body = if detect.payload.is_empty() {
                    "—"
                } else {
                    detect.payload
                };
                let col = if detect.payload.is_empty() {
                    MUTED
                } else {
                    TEXT
                };
                draw_text(dc, fonts.mono, out_rc, body, col, DT_LEFT);
            }
        }
    }
}

unsafe fn paint_visible_watermark_preview(dc: HDC, card: RECT, mark: &Mark, dpi: u32) {
    if !mark.enabled {
        return;
    }
    let sample = resolve_preview_pattern(&mark.pattern);
    let col = blend_hex(mark.rgb, 0x161E2A, f32::from(mark.opacity) / 100.0);
    let size_px = px(dpi, (i32::from(mark.size) * 45 / 100).clamp(10, 26));
    let rgn = CreateRectRgn(card.left + 2, card.top + 2, card.right - 2, card.bottom - 2);
    SelectClipRgn(dc, Some(rgn));
    if mark.position == 0 {
        let esc = (-i32::from(mark.angle)) * 10;
        let font = CreateFontW(
            -size_px,
            0,
            esc,
            esc,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
            w!("Microsoft YaHei UI"),
        );
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, gdi_rgb(col));
        let u16s: Vec<u16> = sample.encode_utf16().collect();
        let sx = px(dpi, ((mark.step[0] as i32) * 45 / 100).clamp(58, 180));
        let sy = px(dpi, ((mark.step[1] as i32) * 45 / 100).clamp(32, 96));
        let mut row = 0;
        let mut y = card.top - sy / 2;
        while y < card.bottom + sy {
            let mut x = card.left - sx / 2 + if row % 2 == 1 { sx / 2 } else { 0 };
            while x < card.right + sx {
                let _ = TextOutW(dc, x, y, &u16s);
                x += sx;
            }
            y += sy;
            row += 1;
        }
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    } else {
        let font = CreateFontW(
            -size_px,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
            w!("Microsoft YaHei UI"),
        );
        let pad = px(dpi, 12);
        let inner = r(
            card.left + pad,
            card.top + pad,
            card.right - pad,
            card.bottom - pad,
        );
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, gdi_rgb(col));
        let mut u16s: Vec<u16> = sample.encode_utf16().collect();
        let mut rc = inner;
        let flags = match mark.position {
            1 => DT_LEFT | DT_TOP,
            2 => DT_RIGHT | DT_TOP,
            3 => DT_LEFT | DT_BOTTOM,
            4 => DT_RIGHT | DT_BOTTOM,
            _ => DT_CENTER | DT_BOTTOM,
        } | DT_SINGLELINE
            | DT_NOPREFIX;
        DrawTextW(dc, &mut u16s, &mut rc, flags);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
    SelectClipRgn(dc, None);
    let _ = DeleteObject(HGDIOBJ(rgn.0));
}
