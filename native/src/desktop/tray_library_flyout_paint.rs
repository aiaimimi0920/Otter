//! No child controls, activation or capture. The subclass reads only a local
//! snapshot and never borrows the application's document or storage state.
use super::*;
use crate::ui_text::text as tr;
use desktop::modal_shell::{aa::rounded, bgr};

const LIME: u32 = 0xd9ff38;
const BG: u32 = 0x0e1218;
const SHELL_BG: u32 = 0x12161d;
const SHELL_BORDER: u32 = 0x282d37;
const DIVIDER: u32 = 0x262c36;
const TEXT_MAIN: u32 = 0xe6ecf4;
const TEXT_BRIGHT: u32 = 0xf7f8ef;
const TEXT_MUTED: u32 = 0x8e98a8;
const INK_DARK: u32 = 0x10140c;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        -height.max(8),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
        w!("Microsoft YaHei UI"),
    )
}

unsafe fn draw_text(
    dc: HDC,
    font: HGDIOBJ,
    mut r: RECT,
    s: &str,
    col: u32,
    align: DRAW_TEXT_FORMAT,
) {
    SelectObject(dc, font);
    let mut v = s.encode_utf16().collect::<Vec<_>>();
    SetTextColor(dc, bgr(col));
    DrawTextW(
        dc,
        &mut v,
        &mut r,
        align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

unsafe fn fill(dc: HDC, r: RECT, c: u32) {
    SetDCBrushColor(dc, bgr(c));
    FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
}

unsafe fn draw_scrollbar(dc: HDC, m: &Model) {
    let Some(sb) = m.scrollbar() else {
        return;
    };
    let color = if m.scroll_drag.is_some() {
        LIME
    } else if m.scroll_hot {
        0x5b6980
    } else {
        0x363f4e
    };
    rounded(
        dc,
        sb.thumb,
        (sb.thumb.right - sb.thumb.left) / 2,
        color,
        color,
    );
}

unsafe fn draw_card(dc: HDC, m: &Model, i: usize, b: RECT, r: i32, ui: HGDIOBJ, badge: HGDIOBJ) {
    let selected = m.selected.iter().position(|&s| s == i);
    let hot_card = matches!(
        m.hot,
        Some(Hit::Card(h) | Hit::Delete(h) | Hit::Recap(h)) if h == i
    );
    let body = if selected.is_some() {
        0x1f261d
    } else if hot_card {
        0x202631
    } else {
        0x191e27
    };
    let border = if selected.is_some() {
        LIME
    } else if hot_card {
        0x3e485b
    } else {
        DIVIDER
    };
    rounded(dc, b, r, body, border);
    let pad = m.px(5);
    let well = rect(
        b.left + pad,
        b.top + pad,
        b.right - pad,
        b.bottom - m.px(21),
    );
    fill(dc, well, 0x0d1117);
    let thumb = m.thumbs.iter().find(|(k, _)| *k == i);
    if let Some((_, t)) = thumb {
        let _ = crate::image_thumbnail::draw::draw(dc, well, t, bgr(0x0d1117).0);
    }
    let caption = if m.lib == 0 {
        let s = &m.data.screenshots[i];
        format!("{}×{}", s.width, s.height)
    } else {
        m.entries[i]
            .label
            .split('·')
            .next()
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let cap_rc = rect(b.left + pad, well.bottom, b.right - pad, b.bottom - m.px(1));
    let cap_col = if thumb.is_some() {
        TEXT_MAIN
    } else {
        TEXT_MUTED
    };
    draw_text(dc, ui, cap_rc, &caption, cap_col, DT_CENTER);
    if m.lib == 0 {
        let s = &m.data.screenshots[i];
        if s.vector_digest.is_some() || s.pending_vectors.is_some() {
            let dot = m.px(6).max(5);
            let cy = (cap_rc.top + cap_rc.bottom) / 2;
            let mark = rect(
                b.left + pad + m.px(2),
                cy - dot / 2,
                b.left + pad + m.px(2) + dot,
                cy - dot / 2 + dot,
            );
            rounded(dc, mark, dot / 2, LIME, LIME);
        }
    }
    if hot_card {
        for (button, rc) in m.buttons(i, b) {
            let hot = m.hot == Some(button);
            let (bg, bd, fg, glyph) = match (button, hot) {
                (Hit::Delete(_), true) => (0x381d22, 0x7a3a45, 0xfca5a5, "×"),
                (Hit::Delete(_), false) => (0x141820, 0x2d3440, 0xf87171, "×"),
                (_, true) => (0x2f3925, LIME, LIME, "⌖"),
                (_, false) => (0x141820, 0x2d3440, 0xc3c8ce, "⌖"),
            };
            rounded(dc, rc, m.px(4), bg, bd);
            draw_text(dc, badge, rc, glyph, fg, DT_CENTER);
        }
    }
    if let Some(n) = selected {
        let sz = m.px(18);
        let pill = rect(
            b.left + pad,
            b.top + pad,
            b.left + pad + sz,
            b.top + pad + sz,
        );
        rounded(dc, pill, m.px(9), LIME, LIME);
        draw_text(dc, badge, pill, &(n + 1).to_string(), INK_DARK, DT_CENTER);
    }
}

unsafe fn draw_footer(dc: HDC, m: &Model, ui: HGDIOBJ, badge: HGDIOBJ) {
    fill(dc, m.rect(0, 354, 356, 36), BG);
    let ftr_y = m.px(354);
    fill(dc, rect(0, ftr_y, m.px(356), ftr_y + 1), DIVIDER);
    let summary = crate::ui_text::format1("tray-selected", "count", m.selected.len() as u32);
    draw_text(
        dc,
        ui,
        m.rect(10, 354, 110, 36),
        &summary,
        TEXT_MAIN,
        DT_LEFT,
    );
    let batch_rc = m.rect(124, 360, 106, 24);
    let batch_bg = if m.hot == Some(Hit::Batch) {
        0x262e3b
    } else {
        0x1d232d
    };
    rounded(dc, batch_rc, m.px(4), batch_bg, 0x354052);
    let batch_key = if m.lib == 0 {
        "tray-files"
    } else {
        "tray-delete"
    };
    draw_text(dc, badge, batch_rc, tr(batch_key), TEXT_MAIN, DT_CENTER);
    let paste_rc = m.rect(244, 360, 104, 24);
    let paste_bg = if m.hot == Some(Hit::Paste) {
        0xe3ff63
    } else {
        LIME
    };
    rounded(dc, paste_rc, m.px(4), paste_bg, paste_bg);
    let paste_key = if m.lib == 0 {
        "tray-paste"
    } else {
        "tray-restore"
    };
    draw_text(dc, badge, paste_rc, tr(paste_key), INK_DARK, DT_CENTER);
}

pub(super) unsafe fn paint(dc: HDC, m: &Model) {
    if m.lib == super::GROUPS_LIB {
        desktop::tray_groups_flyout_paint::paint(dc, &m.groups);
        return;
    }
    let r = m.px(6);
    let ui_font = make_font(m.px(12), 400);
    let badge_font = make_font(m.px(11), 600);
    let ui_obj = if ui_font.is_invalid() {
        GetStockObject(DEFAULT_GUI_FONT)
    } else {
        HGDIOBJ(ui_font.0)
    };
    let badge_obj = if badge_font.is_invalid() {
        ui_obj
    } else {
        HGDIOBJ(badge_font.0)
    };
    let old = SelectObject(dc, ui_obj);
    SetBkMode(dc, TRANSPARENT);
    let shell = m.rect(0, 0, 356, 390);
    fill(dc, shell, SHELL_BG);
    let search_bd = if m.focus { LIME } else { 0x2d3543 };
    rounded(dc, m.rect(8, 6, 286, 32), r, BG, search_bd);
    draw_text(dc, ui_obj, m.rect(12, 6, 18, 32), "⌕", 0x7e8794, DT_CENTER);
    let (q, q_col) = if m.query.is_empty() {
        (tr("tray-find"), 0x727c8c)
    } else if m.all {
        (m.query.as_str(), LIME)
    } else {
        (m.query.as_str(), TEXT_BRIGHT)
    };
    draw_text(dc, ui_obj, m.rect(30, 6, 232, 32), q, q_col, DT_LEFT);
    if !m.query.is_empty() {
        let clear_col = if m.hot == Some(Hit::Clear) {
            TEXT_BRIGHT
        } else {
            TEXT_MUTED
        };
        draw_text(
            dc,
            badge_obj,
            m.rect(265, 6, 26, 32),
            "×",
            clear_col,
            DT_CENTER,
        );
    }
    let title = match m.lib {
        0 => "↗".into(),
        1 => "⚙".into(),
        _ => m.slots.len().to_string(),
    };
    let (hdr_bg, hdr_bd) = if m.hot == Some(Hit::Header) {
        (0x262e3b, LIME)
    } else {
        (0x191e27, 0x2d3543)
    };
    rounded(dc, m.rect(302, 6, 46, 32), r, hdr_bg, hdr_bd);
    let hdr_txt = if m.busy { "…" } else { &title };
    draw_text(
        dc,
        badge_obj,
        m.rect(302, 6, 46, 32),
        hdr_txt,
        LIME,
        DT_CENTER,
    );
    let hdr_y = m.px(44) - 1;
    fill(dc, rect(0, hdr_y, m.px(356), hdr_y + 1), DIVIDER);
    let saved = SaveDC(dc);
    IntersectClipRect(dc, 0, m.px(44), m.px(356), m.px(m.bottom()));
    let mut tip = None;
    for (hit, b) in m.grid() {
        match hit {
            Hit::Chip(i) => {
                let hot = m.hot == Some(hit);
                let c = &m.data.colors[i];
                let rgb = (c.rgb.r as u32) << 16 | (c.rgb.g as u32) << 8 | c.rgb.b as u32;
                rounded(dc, b, r, rgb, if hot { 0xf8fafc } else { 0x2d3440 });
                if hot {
                    tip = Some((b, c.hex.to_ascii_uppercase()));
                }
            }
            Hit::Card(i) => draw_card(dc, m, i, b, r, ui_obj, badge_obj),
            _ => {}
        }
    }
    if m.slots.is_empty() {
        let empty = if m.busy {
            tr("common-loading")
        } else {
            tr("library-empty")
        };
        draw_text(
            dc,
            ui_obj,
            m.rect(16, 80, 324, 180),
            empty,
            0x7e8794,
            DT_CENTER,
        );
    }
    draw_scrollbar(dc, m);
    if let Some((b, s)) = tip {
        let x = b.left.min(m.px(268));
        let rc = rect(x, b.bottom + m.px(2), x + m.px(84), b.bottom + m.px(22));
        rounded(dc, rc, (rc.bottom - rc.top) / 2, 0x090c11, 0x2d3440);
        draw_text(dc, badge_obj, rc, &s, TEXT_MAIN, DT_CENTER);
    }
    let _ = RestoreDC(dc, saved);
    if !m.selected.is_empty() {
        draw_footer(dc, m, ui_obj, badge_obj);
    }
    SetDCBrushColor(dc, bgr(SHELL_BORDER));
    FrameRect(dc, &shell, HBRUSH(GetStockObject(DC_BRUSH).0));
    SelectObject(dc, old);
    if !ui_font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ui_font.0));
    }
    if !badge_font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(badge_font.0));
    }
}
