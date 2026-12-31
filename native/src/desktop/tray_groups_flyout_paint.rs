//! Buffered GDI paint for the `474×390` DIP left-rail tray pin-groups flyout:
//! vertical group rail (`142` DIP, multi-select dots, inline rename, top-right Style A `×`,
//! bottom `Apply` bar) + full-height 3-column thumbnail canvas (`332` DIP, zero bottom footer).
use super::tray_groups_flyout::{
    GroupHit, GroupModel, ScrollAxis, PANEL_HEIGHT, PANEL_WIDTH, RAIL_APPLY_Y, RAIL_TOP_H,
    RAIL_WIDTH,
};
use crate::win_prelude::gdi::*;
use crate::{
    desktop::{
        chrome_skin as skin,
        modal_shell::{aa::rounded, bgr},
        strip_theme,
    },
    ui_text::text as tr,
};
use neuro_mini_ui::theme::Feedback;
use windows::core::w;
use windows::Win32::Foundation::{RECT, SIZE};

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
    let c = strip_theme::current().colors();
    let rad = m.px(5);
    let all_rc = m.rect(6, 5, 81, 25);
    let all_active = m.is_preview_all();
    let all_hot = m.hot == Some(GroupHit::All);
    let (all_bg, all_bd, all_fg) = if all_active {
        (c.down, c.accent, c.text)
    } else if all_hot {
        (c.hot, c.scroll, c.text)
    } else {
        (c.low, c.line, c.muted)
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
        (c.hot, c.accent)
    } else {
        (c.panel, c.edge)
    };
    rounded(dc, cyc_rc, rad, cyc_bg, cyc_bd);
    draw_text(
        dc,
        badge,
        cyc_rc,
        tr("tray-groups-tab-next"),
        c.accent,
        DT_CENTER,
    );

    let top_y = m.px(RAIL_TOP_H) - 1;
    fill(dc, rect(0, top_y, m.px(RAIL_WIDTH), top_y + 1), c.line);
}

unsafe fn draw_group_row(
    dc: HDC,
    m: &GroupModel,
    idx: usize,
    rc: RECT,
    ui: HGDIOBJ,
    badge: HGDIOBJ,
) {
    let theme = strip_theme::current();
    let c = theme.colors();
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
        (c.control, c.accent, c.text)
    } else if selected {
        (c.hot, g.color, c.text)
    } else if hot_row {
        (c.hot, c.scroll, c.text)
    } else {
        (
            c.low,
            c.line,
            if g.count == 0 { c.disabled } else { c.muted },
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
            fill(dc, inner_rc, c.background);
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
            fill(dc, sel_rc, c.down);
        }
        draw_text(dc, ui, txt_rc, &edit.text, c.text, DT_LEFT);
        let caret_x = (txt_rc.left + text_w + m.px(1)).min(txt_rc.right - m.px(2));
        fill(
            dc,
            rect(caret_x, rc.top + m.px(6), caret_x + 1, rc.bottom - m.px(6)),
            c.accent,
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
        let danger = Feedback::Danger.ink(theme);
        rounded(dc, x_rc, m.px(3), c.hot, danger);
        draw_text(dc, badge, x_rc, "×", danger, DT_CENTER);
    } else {
        let x_col = if hot_row || selected { c.muted } else { c.dim };
        draw_text(dc, badge, x_rc, "×", x_col, DT_CENTER);
    }
}

unsafe fn draw_rail_apply(dc: HDC, m: &GroupModel, badge: HGDIOBJ) {
    let c = strip_theme::current().colors();
    let bar_rc = m.rect(0, RAIL_APPLY_Y, RAIL_WIDTH, PANEL_HEIGHT - RAIL_APPLY_Y);
    fill(dc, bar_rc, c.low);
    let top_y = m.px(RAIL_APPLY_Y);
    fill(dc, rect(0, top_y, m.px(RAIL_WIDTH), top_y + 1), c.line);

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
        let style = skin::command(
            skin::Command::Primary,
            skin::interaction(true, m.hot == Some(GroupHit::Apply), false),
            false,
        );
        (style.fill, style.edge, style.ink)
    } else {
        (c.low, c.line, c.disabled)
    };
    rounded(dc, apply_rc, rad, bg, bd);
    draw_text(dc, badge, apply_rc, &label, fg, DT_CENTER);

    if let Some(rev_rc) = m.revert_button_rect() {
        let rev_hot = m.hot == Some(GroupHit::Revert);
        let (r_bg, r_bd, r_fg) = if rev_hot {
            (c.hot, c.scroll, c.text)
        } else {
            (c.panel, c.edge, c.muted)
        };
        rounded(dc, rev_rc, rad, r_bg, r_bd);
        draw_text(dc, badge, rev_rc, "↺", r_fg, DT_CENTER);
    }
}

#[path = "tray_groups_flyout_card.rs"]
mod card;
use card::draw_card;

unsafe fn draw_scrollbar(dc: HDC, m: &GroupModel, axis: ScrollAxis) {
    let Some(sb) = m.scrollbar_for(axis) else {
        return;
    };
    let c = strip_theme::current().colors();
    let dragging = matches!(m.scroll_drag, Some((a, _, _)) if a == axis);
    let color = if dragging {
        c.accent
    } else if m.scroll_hot == Some(axis) {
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

pub(super) unsafe fn paint(dc: HDC, m: &GroupModel) {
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

    let shell = m.rect(0, 0, PANEL_WIDTH, PANEL_HEIGHT);
    fill(dc, shell, c.panel);
    fill(dc, m.rect(0, 0, RAIL_WIDTH, PANEL_HEIGHT), c.background);
    draw_rail_top(dc, m, ui_obj, badge_obj);

    let saved_rail = SaveDC(dc);
    IntersectClipRect(
        dc,
        0,
        m.px(RAIL_TOP_H),
        m.px(RAIL_WIDTH),
        m.px(m.rail_bottom()),
    );
    for (idx, row_rc) in m.rail_rows() {
        draw_group_row(dc, m, idx, row_rc, ui_obj, badge_obj);
    }
    draw_scrollbar(dc, m, ScrollAxis::Rail);
    let _ = RestoreDC(dc, saved_rail);

    if let Some(name) = &m.snapshot.deleted {
        let row = m.undo_rect();
        rounded(
            dc,
            row,
            m.px(5),
            if m.hot == Some(GroupHit::UndoDelete) {
                c.hot
            } else {
                c.low
            },
            c.edge,
        );
        let split = row.right - m.px(46);
        draw_text(
            dc,
            badge_obj,
            RECT {
                left: row.left + m.px(4),
                right: split,
                ..row
            },
            &crate::ui_text::format1("tray-group-deleted", "name", name.as_str()),
            c.muted,
            DT_LEFT,
        );
        draw_text(
            dc,
            badge_obj,
            RECT { left: split, ..row },
            &format!("· {}", tr("common-undo")),
            c.text,
            DT_CENTER,
        );
    }
    draw_rail_apply(dc, m, badge_obj);

    let div_x = m.px(RAIL_WIDTH) - 1;
    fill(dc, rect(div_x, 0, div_x + 1, m.px(PANEL_HEIGHT)), c.line);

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
            c.dim,
            DT_CENTER,
        );
    }
    draw_scrollbar(dc, m, ScrollAxis::Grid);
    let _ = RestoreDC(dc, saved_grid);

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
