//! Shortcuts tab toolbar, 2-column scrollable grid hit-boxes, and scrollbar geometry.
use super::{
    preferences_layout::{EditPlacement, Hit, PrefsState, ShortcutRow},
    preferences_shortcuts_catalog::{Category, CATALOG},
    preferences_theme::px,
};
use crate::display_language::DisplayLanguage;
use windows::Win32::Foundation::RECT;

fn build_shortcut_rows(category: Category) -> Vec<ShortcutRow> {
    let mut rows = Vec::new();
    let show_headers = category == Category::All;
    for &sec in category.sections() {
        let idxs: Vec<usize> = CATALOG
            .iter()
            .enumerate()
            .filter(|(_, e)| e.category == sec)
            .map(|(i, _)| i)
            .collect();
        if idxs.is_empty() {
            continue;
        }
        if show_headers {
            rows.push(ShortcutRow::Header(sec.section_title_key()));
        }
        for pair in idxs.chunks(2) {
            rows.push(ShortcutRow::Pair(pair[0], pair.get(1).copied()));
        }
    }
    rows
}

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) struct ShortcutsGeom {
    pub(super) grid_viewport: RECT,
    pub(super) shortcut_rows: Vec<ShortcutRow>,
    pub(super) scroll_thumb: Option<(RECT, i32, i32)>,
}

pub(super) fn layout_shortcuts(
    state: &PrefsState,
    dpi: u32,
    sheet_l: i32,
    sheet_t: i32,
    sheet_r: i32,
    max_sheet_b: i32,
    hits: &mut Vec<(Hit, RECT)>,
) -> ShortcutsGeom {
    let tb_h = px(dpi, 44);
    let tb_btn_h = px(dpi, 26);
    let tb_y = sheet_t + (tb_h - tb_btn_h) / 2;
    let cat_w = match crate::ui_text::current_language() {
        DisplayLanguage::English => [38, 58, 38, 64, 40, 34],
        DisplayLanguage::SimplifiedChinese => [44, 44, 44, 44, 44, 38],
    };
    let mut cx = sheet_l + px(dpi, 12);
    for (i, &cw_dip) in cat_w.iter().enumerate() {
        let cw = px(dpi, cw_dip);
        hits.push((Hit::ShortcutCat(i), r(cx, tb_y, cx + cw, tb_y + tb_btn_h)));
        cx += cw + px(dpi, 4);
    }
    let rst_w = px(dpi, 54);
    let rst_rc = r(
        sheet_r - px(dpi, 12) - rst_w,
        tb_y,
        sheet_r - px(dpi, 12),
        tb_y + tb_btn_h,
    );
    hits.push((Hit::ShortcutReset, rst_rc));
    let pre_w = px(dpi, 118);
    let pre_r = rst_rc.left - px(dpi, 8);
    hits.push((
        Hit::ShortcutPresetSelect,
        r(pre_r - pre_w, tb_y, pre_r, tb_y + tb_btn_h),
    ));
    let grid_viewport = r(sheet_l, sheet_t + tb_h, sheet_r, max_sheet_b);
    let shortcut_rows = build_shortcut_rows(state.shortcut_cat);
    let sec_h = px(dpi, 32);
    let cell_h = px(dpi, 38);
    let total_h: i32 = shortcut_rows
        .iter()
        .map(|row| match row {
            ShortcutRow::Header(_) => sec_h,
            ShortcutRow::Pair(_, _) => cell_h,
        })
        .sum();
    let vh = (grid_viewport.bottom - grid_viewport.top).max(1);
    let max_scroll = (total_h - vh).max(0);
    let scroll = state.scroll.clamp(0, max_scroll);
    let sb_w = if max_scroll > 0 { px(dpi, 10) } else { 0 };
    let gw = (grid_viewport.right - grid_viewport.left - sb_w).max(2);
    let half = gw / 2;
    let mut cy_pos = grid_viewport.top - scroll;
    for &row in &shortcut_rows {
        match row {
            ShortcutRow::Header(_) => cy_pos += sec_h,
            ShortcutRow::Pair(left, right) => {
                let vt = cy_pos.max(grid_viewport.top);
                let vb = (cy_pos + cell_h).min(grid_viewport.bottom);
                if vb > vt {
                    if CATALOG[left].editable() {
                        hits.push((
                            Hit::ShortcutCell(left),
                            r(grid_viewport.left, vt, grid_viewport.left + half, vb),
                        ));
                    }
                    if let Some(ri) = right {
                        if CATALOG[ri].editable() {
                            hits.push((
                                Hit::ShortcutCell(ri),
                                r(grid_viewport.left + half, vt, grid_viewport.left + gw, vb),
                            ));
                        }
                    }
                }
                cy_pos += cell_h;
            }
        }
    }
    let mut scroll_thumb = None;
    if max_scroll > 0 && vh > px(dpi, 8) + 1 {
        let track_h = (vh - px(dpi, 8)).max(1);
        let thumb_h = ((vh as i64 * track_h as i64) / total_h.max(1) as i64)
            .clamp(px(dpi, 28).min(track_h) as i64, track_h as i64) as i32;
        let travel = (track_h - thumb_h).max(1);
        let top = grid_viewport.top
            + px(dpi, 4)
            + ((scroll as i64 * (track_h - thumb_h) as i64) / max_scroll as i64) as i32;
        let trc = r(
            grid_viewport.right - px(dpi, 8),
            top,
            grid_viewport.right - px(dpi, 2),
            top + thumb_h,
        );
        hits.push((
            Hit::Scrollbar,
            r(
                trc.left - px(dpi, 3),
                trc.top,
                grid_viewport.right,
                trc.bottom,
            ),
        ));
        scroll_thumb = Some((trc, travel, max_scroll));
    }
    ShortcutsGeom {
        grid_viewport,
        shortcut_rows,
        scroll_thumb,
    }
}

fn offset_rc(rc: &mut RECT, dy: i32) {
    rc.top += dy;
    rc.bottom += dy;
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_sheet_scroll(
    scroll_pos: i32,
    dpi: u32,
    sheet_t: i32,
    max_sheet_b: i32,
    content_b: i32,
    sheet_r: i32,
    sheet_hit_start: usize,
    rows: &mut [RECT],
    cards: &mut [RECT],
    hits: &mut Vec<(Hit, RECT)>,
    edits: &mut [EditPlacement],
) -> Option<(RECT, i32, i32)> {
    let vh = (max_sheet_b - sheet_t).max(1);
    let total_h = (content_b - sheet_t).max(vh);
    let max_scroll = (total_h - vh).max(0);
    if max_scroll == 0 {
        return None;
    }
    let scroll = scroll_pos.clamp(0, max_scroll);
    if scroll > 0 {
        for row in rows.iter_mut() {
            offset_rc(row, -scroll);
        }
        for card in cards.iter_mut() {
            offset_rc(card, -scroll);
        }
        for (_, rc) in &mut hits[sheet_hit_start..] {
            offset_rc(rc, -scroll);
        }
        for ep in edits.iter_mut() {
            offset_rc(&mut ep.box_rc, -scroll);
            offset_rc(&mut ep.edit_rc, -scroll);
        }
    }
    // Only cull fully hidden controls. Painting already clips the sheet; shrinking a
    // switch here would change its radius and move its center during scrolling.
    let mut index = 0;
    hits.retain(|(_, rc)| {
        let keep = index < sheet_hit_start || (rc.bottom > sheet_t && rc.top < max_sheet_b);
        index += 1;
        keep
    });
    for ep in edits.iter_mut() {
        ep.visible = ep.box_rc.top >= sheet_t + 1 && ep.box_rc.bottom <= max_sheet_b - 1;
    }
    if vh <= px(dpi, 8) + 1 {
        return None;
    }
    let track_h = (vh - px(dpi, 8)).max(1);
    let thumb_h = ((vh as i64 * track_h as i64) / total_h.max(1) as i64)
        .clamp(px(dpi, 28).min(track_h) as i64, track_h as i64) as i32;
    let travel = (track_h - thumb_h).max(1);
    let top = sheet_t
        + px(dpi, 4)
        + ((scroll as i64 * (track_h - thumb_h) as i64) / max_scroll as i64) as i32;
    let trc = r(
        sheet_r - px(dpi, 8),
        top,
        sheet_r - px(dpi, 2),
        top + thumb_h,
    );
    hits.push((
        Hit::Scrollbar,
        r(trc.left - px(dpi, 3), trc.top, sheet_r, trc.bottom),
    ));
    Some((trc, travel, max_scroll))
}

#[test]
fn tiny_scroll_tracks_do_not_panic_or_escape_the_viewport() {
    for dpi in [96, 120, 144, 192] {
        for height in 0..80 {
            let thumb = apply_sheet_scroll(
                i32::MAX,
                dpi,
                0,
                height,
                320,
                400,
                0,
                &mut [],
                &mut [],
                &mut Vec::new(),
                &mut [],
            );
            if let Some((rc, _, _)) = thumb {
                assert!(rc.top >= 0 && rc.bottom <= height);
            }
        }
    }
}
