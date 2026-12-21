//! Buffered GDI paint for the `474×390` DIP left-rail tray pin-groups flyout:
//! vertical group rail (`142` DIP, multi-select dots, inline rename, top-right Style A `×`,
//! bottom `Apply` bar) + full-height 3-column thumbnail canvas (`332` DIP, zero bottom footer).
use super::tray_groups_flyout::{
    GroupHit, GroupModel, ScrollAxis, PANEL_HEIGHT, PANEL_WIDTH, RAIL_APPLY_Y, RAIL_TOP_H,
    RAIL_WIDTH,
};
use crate::{
    desktop::modal_shell::{aa::rounded, bgr},
    ui_text::text as tr,
};
use windows::{
    core::w,
    Win32::{Foundation::*, Graphics::Gdi::*},
};

const LIME: u32 = 0xd9ff38;
const INK_DARK: u32 = 0x10140c;
const RAIL_BG: u32 = 0x0e1218;
const APPLY_BG: u32 = 0x0c1016;
const SHELL_BG: u32 = 0x12161d;
const SHELL_BORDER: u32 = 0x282d37;
const DIVIDER: u32 = 0x262c36;
const TEXT_MAIN: u32 = 0xe6ecf4;
const TEXT_BRIGHT: u32 = 0xf7f8ef;
const TEXT_MUTED: u32 = 0x8e98a8;
const LIVE_MINT: u32 = 0x34d399;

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
    if r.left >= r.right || r.top >= r.bottom {
        return;
    }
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

unsafe fn draw_dot(dc: HDC, cx: i32, cy: i32, d: i32, color: u32) {
    let r = rect(cx - d / 2, cy - d / 2, cx - d / 2 + d, cy - d / 2 + d);
    rounded(dc, r, d / 2, color, color);
}

unsafe fn draw_rail_top(dc: HDC, m: &GroupModel, ui: HGDIOBJ, badge: HGDIOBJ) {
    let rad = m.px(5);
    let all_rc = m.rect(6, 5, 81, 25);
    let all_active = m.is_preview_all();
    let all_hot = m.hot == Some(GroupHit::All);
    let (all_bg, all_bd, all_fg) = if all_active {
        (0x1e2618, LIME, TEXT_BRIGHT)
    } else if all_hot {
        (0x202631, 0x3e485b, TEXT_MAIN)
    } else {
        (0x161b24, DIVIDER, TEXT_MUTED)
    };
    rounded(dc, all_rc, rad, all_bg, all_bd);
    draw_text(
        dc,
        if all_active { badge } else { ui },
        all_rc,
        tr("tray-groups-tab-all"),
        all_fg,
        DT_CENTER,
    );

    let cyc_rc = m.rect(92, 5, 44, 25);
    let (cyc_bg, cyc_bd) = if m.hot == Some(GroupHit::Cycle) {
        (0x262e3b, LIME)
    } else {
        (0x191e27, 0x2d3543)
    };
    rounded(dc, cyc_rc, rad, cyc_bg, cyc_bd);
    draw_text(
        dc,
        badge,
        cyc_rc,
        tr("tray-groups-tab-next"),
        LIME,
        DT_CENTER,
    );

    let top_y = m.px(RAIL_TOP_H) - 1;
    fill(dc, rect(0, top_y, m.px(RAIL_WIDTH), top_y + 1), DIVIDER);
}

unsafe fn draw_group_row(
    dc: HDC,
    m: &GroupModel,
    idx: usize,
    rc: RECT,
    ui: HGDIOBJ,
    badge: HGDIOBJ,
) {
    let g = &m.snapshot.groups[idx];
    let rad = m.px(6);
    let editing =
        g.id.custom_id()
            .and_then(|cid| m.editing.as_ref().filter(|e| &e.group_id == cid));
    let selected = m.is_preview_selected(&g.id);
    let hot_row = matches!(
        m.hot,
        Some(GroupHit::Group(h) | GroupHit::DeleteGroup(h)) if h == idx
    );
    let (bg, bd, fg) = if editing.is_some() {
        (0x1d232d, LIME, TEXT_BRIGHT)
    } else if selected {
        (0x1d2430, g.color, TEXT_BRIGHT)
    } else if hot_row {
        (0x1d232e, 0x3a4456, TEXT_MAIN)
    } else {
        (
            0x151a22,
            0x222833,
            if g.count == 0 { 0x657080 } else { TEXT_MUTED },
        )
    };
    rounded(dc, rc, rad, bg, bd);

    // Subtle left indicator bar showing live-on-desktop groups when preview differs.
    if editing.is_none() && m.is_dirty() && m.is_desktop_live(&g.id) {
        let bar = rect(
            rc.left + m.px(2),
            rc.top + m.px(6),
            rc.left + m.px(4).max(2),
            rc.bottom - m.px(6),
        );
        fill(dc, bar, g.color);
    }

    // Left color dot (All mode) or rounded multi-select square checkbox (filtered mode).
    let cy = (rc.top + rc.bottom) / 2;
    let cx = rc.left + m.px(12);
    if m.is_preview_all() {
        draw_dot(dc, cx, cy, m.px(6).max(5), g.color);
    } else {
        let box_sz = m.px(9).max(7);
        let box_rc = rect(
            cx - box_sz / 2,
            cy - box_sz / 2,
            cx - box_sz / 2 + box_sz,
            cy - box_sz / 2 + box_sz,
        );
        let fill_col = if selected { g.color } else { bg };
        rounded(dc, box_rc, m.px(2), fill_col, g.color);
        if selected {
            let inner = m.px(3).max(2);
            let inner_rc = rect(
                cx - inner / 2,
                cy - inner / 2,
                cx - inner / 2 + inner,
                cy - inner / 2 + inner,
            );
            fill(dc, inner_rc, 0x0d1117);
        }
    }

    if let Some(edit) = editing {
        let txt_rc = rect(rc.left + m.px(20), rc.top, rc.right - m.px(6), rc.bottom);
        let wide: Vec<u16> = edit.text.encode_utf16().collect();
        SelectObject(dc, ui);
        let mut sz = SIZE::default();
        if !wide.is_empty() {
            let _ = GetTextExtentPoint32W(dc, &wide, &mut sz);
        }
        let max_w = (txt_rc.right - txt_rc.left - m.px(2)).max(0);
        let text_w = sz.cx.min(max_w);
        if edit.select_all && text_w > 0 {
            let sel_rc = rect(
                txt_rc.left,
                rc.top + m.px(5),
                txt_rc.left + text_w + m.px(2),
                rc.bottom - m.px(5),
            );
            fill(dc, sel_rc, 0x3b4820);
        }
        draw_text(dc, ui, txt_rc, &edit.text, TEXT_BRIGHT, DT_LEFT);
        let caret_x = (txt_rc.left + text_w + m.px(1)).min(txt_rc.right - m.px(2));
        fill(
            dc,
            rect(caret_x, rc.top + m.px(6), caret_x + 1, rc.bottom - m.px(6)),
            LIME,
        );
        return;
    }

    let right_pad = if g.id.is_ungrouped() {
        m.px(8)
    } else {
        m.px(17)
    };
    let txt_rc = rect(rc.left + m.px(20), rc.top, rc.right - right_pad, rc.bottom);
    draw_text(
        dc,
        if selected { badge } else { ui },
        txt_rc,
        &g.name,
        fg,
        DT_LEFT,
    );

    // Built-in "Ungrouped" is permanent; custom groups render Style A top-right ×.
    let Some(x_rc) = m.group_delete_button_for(idx, rc) else {
        return;
    };
    let x_hot = m.hot == Some(GroupHit::DeleteGroup(idx));
    if x_hot {
        rounded(dc, x_rc, m.px(3), 0x381d22, 0x7a3a45);
        draw_text(dc, badge, x_rc, "×", 0xfca5a5, DT_CENTER);
    } else {
        let x_col = if hot_row || selected {
            0x9ba6b8
        } else {
            0x6d788a
        };
        draw_text(dc, badge, x_rc, "×", x_col, DT_CENTER);
    }
}

unsafe fn draw_rail_apply(dc: HDC, m: &GroupModel, badge: HGDIOBJ) {
    let bar_rc = m.rect(0, RAIL_APPLY_Y, RAIL_WIDTH, PANEL_HEIGHT - RAIL_APPLY_Y);
    fill(dc, bar_rc, APPLY_BG);
    let top_y = m.px(RAIL_APPLY_Y);
    fill(dc, rect(0, top_y, m.px(RAIL_WIDTH), top_y + 1), DIVIDER);

    let rad = m.px(5);
    let dirty = m.is_dirty();
    let apply_rc = m.apply_button_rect();
    let label = if !dirty {
        tr("tray-groups-apply").to_owned()
    } else if m.is_preview_all() {
        tr("tray-groups-apply-all").to_owned()
    } else if m.preview_selected.len() > 1 {
        crate::ui_text::format1(
            "tray-groups-apply-count",
            "count",
            m.preview_selected.len() as u32,
        )
    } else {
        tr("tray-groups-apply").to_owned()
    };
    let (bg, bd, fg) = if dirty {
        let fill_col = if m.hot == Some(GroupHit::Apply) {
            0xe4ff66
        } else {
            LIME
        };
        (fill_col, fill_col, INK_DARK)
    } else {
        (0x161b23, 0x232a35, 0x5b6677)
    };
    rounded(dc, apply_rc, rad, bg, bd);
    draw_text(dc, badge, apply_rc, &label, fg, DT_CENTER);

    if let Some(rev_rc) = m.revert_button_rect() {
        let rev_hot = m.hot == Some(GroupHit::Revert);
        let (r_bg, r_bd, r_fg) = if rev_hot {
            (0x242c3b, 0x4a576d, TEXT_BRIGHT)
        } else {
            (0x191f2a, 0x303949, TEXT_MUTED)
        };
        rounded(dc, rev_rc, rad, r_bg, r_bd);
        draw_text(dc, badge, rev_rc, "↺", r_fg, DT_CENTER);
    }
}

unsafe fn draw_card(
    dc: HDC,
    m: &GroupModel,
    pin_idx: usize,
    b: RECT,
    r: i32,
    ui: HGDIOBJ,
    badge: HGDIOBJ,
) {
    let pin = &m.snapshot.pins[pin_idx];
    let hot_card = matches!(
        m.hot,
        Some(GroupHit::Card(h) | GroupHit::RemovePin(h)) if h == pin_idx
    );
    let body = if hot_card { 0x202631 } else { 0x191e27 };
    let border = if hot_card { 0x3e485b } else { DIVIDER };
    rounded(dc, b, r, body, border);
    let pad = m.px(5);
    let well = rect(
        b.left + pad,
        b.top + pad,
        b.right - pad,
        b.bottom - m.px(20),
    );
    fill(dc, well, 0x0d1117);
    if let Some(thumb) = &pin.thumb {
        let _ = crate::image_thumbnail::draw::draw(dc, well, thumb, bgr(0x0d1117).0);
    } else if pin.is_live {
        let badge_w = m.px(42);
        let badge_h = m.px(17);
        let cx = (well.left + well.right) / 2;
        let cy = (well.top + well.bottom) / 2;
        let pill = rect(
            cx - badge_w / 2,
            cy - badge_h / 2,
            cx + badge_w / 2,
            cy + badge_h / 2,
        );
        rounded(dc, pill, m.px(4), 0x13221d, 0x234c3c);
        draw_text(dc, badge, pill, "LIVE", LIVE_MINT, DT_CENTER);
    }
    let caption = if pin.width > 0 && pin.height > 0 {
        if pin.is_live {
            format!("LIVE · {}×{}", pin.width, pin.height)
        } else {
            format!("{}×{}", pin.width, pin.height)
        }
    } else if pin.is_live {
        "LIVE".into()
    } else {
        String::new()
    };
    let mut cap_rc = rect(b.left + pad, well.bottom, b.right - pad, b.bottom - m.px(1));
    if m.is_preview_all() || m.preview_selected.len() > 1 {
        if let Some(col) = pin.group_color {
            let dot = m.px(5).max(4);
            let cy = (cap_rc.top + cap_rc.bottom) / 2;
            draw_dot(dc, b.left + pad + m.px(2) + dot / 2, cy, dot, col);
            cap_rc.left += dot + m.px(4);
        }
    }
    draw_text(dc, ui, cap_rc, &caption, TEXT_MAIN, DT_CENTER);
    if hot_card {
        if let Some(rc) = m.card_remove_button(b, pin_idx) {
            let hot = m.hot == Some(GroupHit::RemovePin(pin_idx));
            let (bg, bd, fg) = if hot {
                (0x381d22, 0x7a3a45, 0xfca5a5)
            } else {
                (0x141820, 0x2d3440, 0xf87171)
            };
            rounded(dc, rc, m.px(4), bg, bd);
            draw_text(dc, badge, rc, "×", fg, DT_CENTER);
        }
    }
}

unsafe fn draw_scrollbar(dc: HDC, m: &GroupModel, axis: ScrollAxis) {
    let Some(sb) = m.scrollbar_for(axis) else {
        return;
    };
    let dragging = matches!(m.scroll_drag, Some((a, _, _)) if a == axis);
    let color = if dragging {
        LIME
    } else if m.scroll_hot == Some(axis) {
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

pub(super) unsafe fn paint(dc: HDC, m: &GroupModel) {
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

    let shell = m.rect(0, 0, PANEL_WIDTH, PANEL_HEIGHT);
    fill(dc, shell, SHELL_BG);
    fill(dc, m.rect(0, 0, RAIL_WIDTH, PANEL_HEIGHT), RAIL_BG);
    draw_rail_top(dc, m, ui_obj, badge_obj);

    let saved_rail = SaveDC(dc);
    IntersectClipRect(
        dc,
        0,
        m.px(RAIL_TOP_H),
        m.px(RAIL_WIDTH),
        m.px(RAIL_APPLY_Y),
    );
    for (idx, row_rc) in m.rail_rows() {
        draw_group_row(dc, m, idx, row_rc, ui_obj, badge_obj);
    }
    draw_scrollbar(dc, m, ScrollAxis::Rail);
    let _ = RestoreDC(dc, saved_rail);

    draw_rail_apply(dc, m, badge_obj);

    let div_x = m.px(RAIL_WIDTH) - 1;
    fill(dc, rect(div_x, 0, div_x + 1, m.px(PANEL_HEIGHT)), DIVIDER);

    let saved_grid = SaveDC(dc);
    IntersectClipRect(
        dc,
        m.px(RAIL_WIDTH),
        0,
        m.px(PANEL_WIDTH),
        m.px(PANEL_HEIGHT),
    );
    for (pin_idx, b) in m.grid() {
        draw_card(dc, m, pin_idx, b, r, ui_obj, badge_obj);
    }
    if m.visible_pins.is_empty() {
        let key = if m.is_preview_all() {
            "tray-groups-no-pins"
        } else {
            "tray-groups-selected-empty"
        };
        draw_text(
            dc,
            ui_obj,
            m.rect(RAIL_WIDTH + 16, 100, PANEL_WIDTH - RAIL_WIDTH - 32, 180),
            tr(key),
            0x7e8794,
            DT_CENTER,
        );
    }
    draw_scrollbar(dc, m, ScrollAxis::Grid);
    let _ = RestoreDC(dc, saved_grid);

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
