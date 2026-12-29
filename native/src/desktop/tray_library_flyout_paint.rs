//! The EDIT paints its own clipped text. Everything else uses a local snapshot.
use super::*;
use crate::desktop::{chrome_skin as skin, strip_theme};
use crate::ui_text::text as tr;
use desktop::modal_shell::{aa::rounded, bgr};
use neuro_mini_ui::theme::Feedback;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) unsafe fn make_font(height: i32, weight: i32) -> HFONT {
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
    let c = strip_theme::current().colors();
    let color = if m.scroll_drag.is_some() {
        c.accent
    } else if m.scroll_hot {
        c.muted
    } else {
        c.scroll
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
    let theme = strip_theme::current();
    let c = theme.colors();
    let selected = m.selected.iter().position(|&s| s == i);
    let hot_card = matches!(
        m.hot,
        Some(Hit::Card(h) | Hit::Delete(h) | Hit::Recap(h)) if h == i
    );
    let body = if selected.is_some() {
        c.down
    } else if hot_card {
        c.hot
    } else {
        c.panel
    };
    let border = if selected.is_some() {
        c.accent
    } else if hot_card {
        c.scroll
    } else {
        c.line
    };
    rounded(dc, b, r, body, border);
    let pad = m.px(5);
    let well = rect(
        b.left + pad,
        b.top + pad,
        b.right - pad,
        b.bottom - m.px(21),
    );
    fill(dc, well, c.background);
    let thumb = m.thumbs.iter().find(|(k, _)| *k == i);
    if let Some((_, t)) = thumb {
        let _ = crate::image_thumbnail::draw::draw(dc, well, t, bgr(c.background).0);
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
    let cap_col = if thumb.is_some() { c.text } else { c.muted };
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
            rounded(dc, mark, dot / 2, c.accent, c.accent);
        }
    }
    if hot_card {
        let danger = Feedback::Danger.ink(theme);
        for (button, rc) in m.buttons(i, b) {
            let hot = m.hot == Some(button);
            let (bg, bd, fg, glyph) = match (button, hot) {
                (Hit::Delete(_), true) => (c.hot, danger, danger, "×"),
                (Hit::Delete(_), false) => (c.low, c.edge, danger, "×"),
                (_, true) => (c.down, c.accent, c.accent, "⌖"),
                (_, false) => (c.low, c.edge, c.muted, "⌖"),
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
        rounded(dc, pill, m.px(9), c.accent, c.accent);
        draw_text(dc, badge, pill, &(n + 1).to_string(), c.thumb_on, DT_CENTER);
    }
}

unsafe fn draw_footer(dc: HDC, m: &Model, ui: HGDIOBJ, badge: HGDIOBJ) {
    let c = strip_theme::current().colors();
    fill(dc, m.rect(0, 354, 356, 36), c.background);
    let ftr_y = m.px(354);
    fill(dc, rect(0, ftr_y, m.px(356), ftr_y + 1), c.line);
    let summary = crate::ui_text::format1("tray-selected", "count", m.selected.len() as u32);
    draw_text(dc, ui, m.rect(10, 354, 110, 36), &summary, c.text, DT_LEFT);
    let batch_rc = m.rect(124, 360, 106, 24);
    let batch_bg = if m.hot == Some(Hit::Batch) {
        c.hot
    } else {
        c.control
    };
    rounded(dc, batch_rc, m.px(4), batch_bg, c.edge);
    let batch_key = Page::flyout(m.lib).batch();
    draw_text(dc, badge, batch_rc, tr(batch_key), c.text, DT_CENTER);
    let paste_rc = m.rect(244, 360, 104, 24);
    let paste = skin::command(
        skin::Command::Primary,
        skin::interaction(true, m.hot == Some(Hit::Paste), false),
        false,
    );
    rounded(dc, paste_rc, m.px(4), paste.fill, paste.edge);
    let paste_key = Page::flyout(m.lib).paste();
    draw_text(dc, badge, paste_rc, tr(paste_key), paste.ink, DT_CENTER);
}

pub(super) unsafe fn paint(dc: HDC, m: &Model) {
    if m.lib == super::GROUPS_LIB {
        desktop::tray_groups_flyout_paint::paint(dc, &m.groups);
        return;
    }
    let c = strip_theme::current().colors();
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
    fill(dc, shell, c.panel);
    let search_bd = if m.focus { c.accent } else { c.edge };
    rounded(dc, m.rect(8, 6, 286, 32), r, c.background, search_bd);
    draw_text(dc, ui_obj, m.rect(12, 6, 18, 32), "⌕", c.dim, DT_CENTER);
    if !m.query.is_empty() {
        let clear_col = if m.hot == Some(Hit::Clear) {
            c.text
        } else {
            c.muted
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
    let page = Page::flyout(m.lib);
    let (hdr_bg, hdr_bd) = if m.hot == Some(Hit::Header) {
        (c.hot, c.accent)
    } else {
        (c.panel, c.edge)
    };
    rounded(dc, m.rect(302, 6, 46, 32), r, hdr_bg, hdr_bd);
    let hdr_txt = if m.busy { "…" } else { "↗" };
    draw_text(
        dc,
        ui_obj,
        m.rect(302, 6, 46, 32),
        hdr_txt,
        c.text,
        DT_CENTER,
    );
    let hdr_y = m.px(44) - 1;
    fill(dc, rect(0, hdr_y, m.px(356), hdr_y + 1), c.line);
    let saved = SaveDC(dc);
    IntersectClipRect(dc, 0, m.px(44), m.px(356), m.px(m.bottom()));
    let mut tip = None;
    for (hit, b) in m.grid() {
        match hit {
            Hit::Chip(i) => {
                let hot = m.hot == Some(hit);
                let chip = &m.data.colors[i];
                let rgb = (chip.rgb.r as u32) << 16 | (chip.rgb.g as u32) << 8 | chip.rgb.b as u32;
                rounded(dc, b, r, rgb, if hot { c.text } else { c.edge });
                if hot {
                    tip = Some((b, chip.hex.to_ascii_uppercase()));
                }
            }
            Hit::Card(i) => draw_card(dc, m, i, b, r, ui_obj, badge_obj),
            _ => {}
        }
    }
    if m.slots.is_empty() && m.colors.is_empty() {
        let empty = if m.busy || m.loading {
            tr("library-loading")
        } else {
            tr(page.empty(!m.query.trim().is_empty()))
        };
        draw_text(
            dc,
            ui_obj,
            m.rect(16, 80, 324, 180),
            empty,
            c.dim,
            DT_CENTER,
        );
    }
    draw_scrollbar(dc, m);
    if let Some((b, s)) = tip {
        let x = b.left.min(m.px(268));
        let rc = rect(x, b.bottom + m.px(2), x + m.px(84), b.bottom + m.px(22));
        rounded(dc, rc, (rc.bottom - rc.top) / 2, c.background, c.edge);
        draw_text(dc, badge_obj, rc, &s, c.text, DT_CENTER);
    }
    let _ = RestoreDC(dc, saved);
    if !m.selected.is_empty() {
        draw_footer(dc, m, ui_obj, badge_obj);
    }
    if m.hot == Some(Hit::Header) && !m.busy {
        let tip = m.rect(90, 45, 258, 26);
        rounded(dc, tip, r, c.background, c.edge);
        draw_text(dc, ui_obj, tip, tr(page.open_tip()), c.text, DT_CENTER);
    }
    SetDCBrushColor(dc, bgr(c.edge));
    FrameRect(dc, &shell, HBRUSH(GetStockObject(DC_BRUSH).0));
    SelectObject(dc, old);
    if !ui_font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ui_font.0));
    }
    if !badge_font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(badge_font.0));
    }
}
