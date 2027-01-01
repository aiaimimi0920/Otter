//! Direct2D + ClearType painter for the Shortcuts tab: Loom toolbar (`全部 | 捕获 | 贴图 | 标注 |
//! 编辑` + one-shot template chips + `恢复默认`) and scrollable 2-column 52-item `<kbd>` keycap grid
//! with dashed `未设置` badges, bottom key bevels, and slim floating scrollbar.
use super::{
    preferences_layout::{Hit, Layout, PrefsState, ShortcutRow},
    preferences_selects::shortcut_preset_label,
    preferences_shortcuts_catalog::{Category, CATALOG},
    preferences_theme::*,
};
use crate::ui_text::text;
use crate::win_prelude::gdi::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{ID2D1DCRenderTarget, D2D1_ANTIALIAS_MODE_ALIASED};

const CAT_KEYS: [&str; 6] = [
    "preferences-shortcut-cat-all",
    "preferences-shortcut-cat-capture",
    "preferences-shortcut-cat-sticker",
    "preferences-shortcut-cat-annotate",
    "preferences-shortcut-cat-edit",
    "preferences-shortcut-cat-art",
];

struct CapSpec {
    rc: RECT,
    text: String,
    fill: u32,
    border: u32,
    bevel: Option<u32>,
    fg: u32,
    dashed: bool,
}

struct SepSpec {
    rc: RECT,
    text: String,
}

pub(super) unsafe fn paint(
    dc: HDC,
    rt: &ID2D1DCRenderTarget,
    fonts: &Fonts,
    state: &PrefsState,
    lay: &Layout,
) {
    let dpi = lay.dpi;
    let vp = lay.grid_viewport;
    let sec_h = px(dpi, 32);
    let cell_h = px(dpi, 38);
    let sb_w = if lay.scroll_thumb.is_some() {
        px(dpi, 10)
    } else {
        0
    };
    let gw = (vp.right - vp.left - sb_w).max(2);
    let half = gw / 2;
    let max_scroll = lay.scroll_thumb.map_or(0, |(_, _, m)| m);
    let scroll = state.scroll.clamp(0, max_scroll);

    // Pre-measure visible cell keycaps so D2D paints crisp rounded chips before ClearType text.
    let mut caps: Vec<CapSpec> = Vec::with_capacity(96);
    let mut seps: Vec<SepSpec> = Vec::with_capacity(48);
    let mut cell_labels: Vec<(RECT, &'static str, u32)> = Vec::with_capacity(48);
    let mut sec_labels: Vec<(RECT, &'static str)> = Vec::with_capacity(6);
    let mut cell_bgs: Vec<(RECT, u32)> = Vec::new();
    let mut sec_bgs: Vec<RECT> = Vec::new();
    let mut h_lines: Vec<(i32, i32, i32)> = Vec::new();
    let mut v_lines: Vec<(i32, i32, i32)> = Vec::new();

    let mut cy = vp.top - scroll;
    for &row in &lay.shortcut_rows {
        let rh = match row {
            ShortcutRow::Header(_) => sec_h,
            ShortcutRow::Pair(_, _) => cell_h,
        };
        if cy + rh > vp.top && cy < vp.bottom {
            match row {
                ShortcutRow::Header(key) => {
                    let hrc = RECT {
                        left: vp.left + 1,
                        top: cy.max(vp.top),
                        right: vp.left + gw,
                        bottom: (cy + rh).min(vp.bottom),
                    };
                    sec_bgs.push(hrc);
                    sec_labels.push((
                        RECT {
                            left: vp.left + px(dpi, 16),
                            top: cy,
                            right: vp.left + gw - px(dpi, 12),
                            bottom: cy + rh,
                        },
                        text(key),
                    ));
                    if cy + rh < vp.bottom {
                        h_lines.push((vp.left + 1, vp.left + gw, cy + rh));
                    }
                }
                ShortcutRow::Pair(left, right) => {
                    let lrc = RECT {
                        left: vp.left + 1,
                        top: cy,
                        right: vp.left + half,
                        bottom: cy + rh,
                    };
                    collect_cell(
                        dc,
                        fonts,
                        dpi,
                        state,
                        left,
                        lrc,
                        &mut cell_bgs,
                        &mut caps,
                        &mut seps,
                        &mut cell_labels,
                    );
                    if let Some(ri) = right {
                        let rrc = RECT {
                            left: vp.left + half,
                            top: cy,
                            right: vp.left + gw,
                            bottom: cy + rh,
                        };
                        collect_cell(
                            dc,
                            fonts,
                            dpi,
                            state,
                            ri,
                            rrc,
                            &mut cell_bgs,
                            &mut caps,
                            &mut seps,
                            &mut cell_labels,
                        );
                    }
                    v_lines.push((vp.left + half, cy.max(vp.top), (cy + rh).min(vp.bottom)));
                    if cy + rh < vp.bottom {
                        h_lines.push((vp.left + 1, vp.left + gw, cy + rh));
                    }
                }
            }
        }
        cy += rh;
    }

    // Pass 1: Direct2D shapes & borders
    rt.BeginDraw();
    fill_stroke_rr(rt, lay.sheet, pxf(dpi, 6.0), PANEL, LINE, pxf(dpi, 1.0));
    draw_line(
        rt,
        lay.sheet.left as f32 + 1.0,
        vp.top as f32 + 0.5,
        lay.sheet.right as f32 - 1.0,
        vp.top as f32 + 0.5,
        DIVIDER,
        1.0,
    );

    for i in 0..Category::ALL.len() {
        if let Some(rc) = lay.rect_of(Hit::ShortcutCat(i)) {
            let active = state.shortcut_cat == Category::ALL[i];
            draw_button_chrome(
                rt,
                rc,
                if active {
                    BtnKind::TabActive
                } else {
                    BtnKind::TabIdle
                },
                state.hover == Some(Hit::ShortcutCat(i)),
                false,
                dpi,
            );
        }
    }
    if let Some(rc) = lay.rect_of(Hit::ShortcutPresetSelect) {
        draw_select_chrome(
            rt,
            rc,
            state.open_select == Some(Hit::ShortcutPresetSelect),
            state.hover == Some(Hit::ShortcutPresetSelect),
            false,
            dpi,
        );
    }
    if let Some(rc) = lay.rect_of(Hit::ShortcutReset) {
        draw_button_chrome(
            rt,
            rc,
            BtnKind::Secondary,
            state.hover == Some(Hit::ShortcutReset),
            false,
            dpi,
        );
    }

    let clip = D2D_RECT_F {
        left: (vp.left + 1) as f32,
        top: (vp.top + 1) as f32,
        right: (vp.right - 1) as f32,
        bottom: (vp.bottom - 1) as f32,
    };
    rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
    for rc in &sec_bgs {
        fill_rect(rt, *rc, PANEL_SUB);
    }
    for &(rc, bg) in &cell_bgs {
        fill_rect(rt, rc, bg);
    }
    for &(x0, x1, y) in &h_lines {
        draw_line(
            rt,
            x0 as f32,
            y as f32 - 0.5,
            x1 as f32,
            y as f32 - 0.5,
            DIVIDER,
            1.0,
        );
    }
    for &(x, y0, y1) in &v_lines {
        draw_line(
            rt,
            x as f32 + 0.5,
            y0 as f32,
            x as f32 + 0.5,
            y1 as f32,
            DIVIDER,
            1.0,
        );
    }
    for cap in &caps {
        if cap.dashed {
            fill_rr(rt, cap.rc, pxf(dpi, 4.0), cap.fill);
            draw_dashed_rr(rt, cap.rc, cap.border, dpi);
        } else {
            fill_stroke_rr(
                rt,
                cap.rc,
                pxf(dpi, 4.0),
                cap.fill,
                cap.border,
                pxf(dpi, 1.0),
            );
            if let Some(bevel) = cap.bevel {
                draw_line(
                    rt,
                    cap.rc.left as f32 + pxf(dpi, 3.0),
                    cap.rc.bottom as f32 - 0.5,
                    cap.rc.right as f32 - pxf(dpi, 3.0),
                    cap.rc.bottom as f32 - 0.5,
                    bevel,
                    pxf(dpi, 1.2),
                );
            }
        }
    }
    if let Some((thumb, _, _)) = lay.scroll_thumb {
        let hot = state.hover == Some(Hit::Scrollbar) || state.thumb_drag.is_some();
        let col = if state.thumb_drag.is_some() {
            focus_color()
        } else if hot {
            SCROLL_THUMB_HOT
        } else {
            SCROLL_THUMB
        };
        fill_rr(rt, thumb, (thumb.right - thumb.left) as f32 * 0.5, col);
    }
    rt.PopAxisAlignedClip();
    stroke_rr(rt, lay.sheet, pxf(dpi, 6.0), LINE, pxf(dpi, 1.0));
    let _ = rt.EndDraw(None, None);

    // Pass 2: Crisp ClearType text (toolbar + clipped viewport rows)
    for (i, key) in CAT_KEYS.iter().enumerate() {
        if let Some(rc) = lay.rect_of(Hit::ShortcutCat(i)) {
            let active = state.shortcut_cat == Category::ALL[i];
            let col = if active || state.hover == Some(Hit::ShortcutCat(i)) {
                TEXT
            } else {
                MUTED
            };
            draw_text(dc, fonts.body, rc, text(key), col, DT_CENTER);
        }
    }
    if let Some(rc) = lay.rect_of(Hit::ShortcutPresetSelect) {
        let trc = RECT {
            left: rc.left + px(dpi, 10),
            top: rc.top,
            right: rc.right - px(dpi, 22),
            bottom: rc.bottom,
        };
        draw_text(
            dc,
            fonts.body,
            trc,
            shortcut_preset_label(state.shortcut_preset_idx),
            TEXT,
            DT_LEFT,
        );
    }
    if let Some(rc) = lay.rect_of(Hit::ShortcutReset) {
        draw_text(
            dc,
            fonts.body,
            rc,
            text("preferences-shortcut-reset-short"),
            TEXT,
            DT_CENTER,
        );
    }

    let rgn = CreateRectRgn(vp.left + 1, vp.top + 1, vp.right - 1, vp.bottom - 1);
    SelectClipRgn(dc, Some(rgn));
    for (rc, lbl) in sec_labels {
        draw_text(dc, fonts.small, rc, lbl, MUTED, DT_LEFT);
    }
    for (rc, lbl, col) in cell_labels {
        draw_text(dc, fonts.body, rc, lbl, col, DT_LEFT);
    }
    for sep in seps {
        draw_text(dc, fonts.small, sep.rc, &sep.text, MUTED, DT_CENTER);
    }
    for cap in caps {
        let f = if cap.dashed { fonts.small } else { fonts.mono };
        draw_text(dc, f, cap.rc, &cap.text, cap.fg, DT_CENTER);
    }
    SelectClipRgn(dc, None);
    let _ = DeleteObject(HGDIOBJ(rgn.0));
}

#[allow(clippy::too_many_arguments)]
unsafe fn collect_cell(
    dc: HDC,
    fonts: &Fonts,
    dpi: u32,
    state: &PrefsState,
    idx: usize,
    rc: RECT,
    cell_bgs: &mut Vec<(RECT, u32)>,
    caps: &mut Vec<CapSpec>,
    seps: &mut Vec<SepSpec>,
    labels: &mut Vec<(RECT, &'static str, u32)>,
) {
    let entry = CATALOG[idx];
    let armed = state.armed_slot == Some(idx);
    let hot = state.hover == Some(Hit::ShortcutCell(idx));
    if armed {
        cell_bgs.push((rc, SIGNAL_SOFT));
    } else if hot {
        cell_bgs.push((rc, ROW_HOVER));
    }

    let pad = px(dpi, 14);
    let cap_h = px(dpi, 24);
    let cap_top = rc.top + (rc.bottom - rc.top - cap_h) / 2;
    let mut right = rc.right - pad;

    if armed {
        let txt = text("preferences-shortcut-press");
        let w = (measure_text(dc, fonts.small, txt) + px(dpi, 14)).max(px(dpi, 68));
        caps.push(CapSpec {
            rc: RECT {
                left: right - w,
                top: cap_top,
                right,
                bottom: cap_top + cap_h,
            },
            text: txt.into(),
            fill: SIGNAL_SOFT,
            border: focus_color(),
            bevel: None,
            fg: SIGNAL,
            dashed: false,
        });
        right -= w + px(dpi, 6);
    } else {
        let seqs = entry.keycaps(&state.draft.shortcuts);
        if seqs.is_empty() {
            let txt = text("preferences-shortcut-unset");
            let w = (measure_text(dc, fonts.small, txt) + px(dpi, 14)).max(px(dpi, 48));
            caps.push(CapSpec {
                rc: RECT {
                    left: right - w,
                    top: cap_top,
                    right,
                    bottom: cap_top + cap_h,
                },
                text: txt.into(),
                fill: PANEL_SUB,
                border: if hot { LINE_HOT } else { LINE },
                bevel: None,
                fg: MUTED,
                dashed: true,
            });
            right -= w + px(dpi, 6);
        } else {
            let or_sep = text("preferences-shortcut-or");
            for (si, seq) in seqs.iter().enumerate().rev() {
                for (ki, tok) in seq.iter().enumerate().rev() {
                    let w = (measure_text(dc, fonts.mono, tok) + px(dpi, 14)).max(px(dpi, 26));
                    let left = right - w;
                    caps.push(CapSpec {
                        rc: RECT {
                            left,
                            top: cap_top,
                            right,
                            bottom: cap_top + cap_h,
                        },
                        text: tok.clone(),
                        fill: if hot { CONTROL_HOVER } else { CONTROL },
                        border: if hot { LINE_HOT } else { LINE },
                        bevel: Some(KBD_BEVEL),
                        fg: if entry.editable() { TEXT } else { MUTED },
                        dashed: false,
                    });
                    right = left - px(dpi, 3);
                    if ki > 0 {
                        let sw = measure_text(dc, fonts.small, "+") + px(dpi, 6);
                        seps.push(SepSpec {
                            rc: RECT {
                                left: right - sw,
                                top: cap_top,
                                right,
                                bottom: cap_top + cap_h,
                            },
                            text: "+".into(),
                        });
                        right -= sw + px(dpi, 2);
                    }
                }
                if si > 0 {
                    let sw = measure_text(dc, fonts.small, or_sep) + px(dpi, 8);
                    seps.push(SepSpec {
                        rc: RECT {
                            left: right - sw,
                            top: cap_top,
                            right,
                            bottom: cap_top + cap_h,
                        },
                        text: or_sep.into(),
                    });
                    right -= sw + px(dpi, 3);
                }
            }
        }
    }

    labels.push((
        RECT {
            left: rc.left + pad,
            top: rc.top,
            right: (right - px(dpi, 6)).max(rc.left + pad),
            bottom: rc.bottom,
        },
        text(entry.label_key),
        if entry.editable() { TEXT } else { MUTED },
    ));
}
