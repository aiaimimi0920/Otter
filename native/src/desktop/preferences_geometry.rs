//! Single-pass pixel geometry calculation shared by the Direct2D painter, hit-tester, and native
//! EDIT control host across all seven Loom-aligned Preferences tabs (with unified sheet scrolling).
use super::{
    preferences_geometry_shortcuts::{apply_sheet_scroll, layout_shortcuts},
    preferences_layout::{
        EditPlacement, EditSlot, Hit, Layout, Page, PrefsState, UpdateUi, FOOTER_H, HEADER_H,
    },
    preferences_theme::px,
};
use crate::{app_settings_document::ProxyMode, display_language::DisplayLanguage};
use windows::Win32::Foundation::RECT;

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn edit_inset(box_rc: RECT, dpi: u32) -> RECT {
    let pad = px(dpi, 8);
    let text_h = px(dpi, 17);
    let top = (box_rc.top + box_rc.bottom - text_h) / 2;
    r(box_rc.left + pad, top, box_rc.right - pad, top + text_h)
}

fn push_edit(edits: &mut Vec<EditPlacement>, slot: EditSlot, box_rc: RECT, dpi: u32) {
    edits.push(EditPlacement {
        slot,
        box_rc,
        edit_rc: edit_inset(box_rc, dpi),
        visible: true,
    });
}

pub(super) fn compute_layout(state: &PrefsState, client: RECT, dpi: u32) -> Layout {
    let w = (client.right - client.left).max(1);
    let h = (client.bottom - client.top).max(1);
    let hdr_h = px(dpi, HEADER_H);
    let ftr_h = px(dpi, FOOTER_H);
    let header = r(0, 0, w, hdr_h);
    let body = r(0, hdr_h, w, (h - ftr_h).max(hdr_h));
    let footer = r(0, body.bottom, w, h);
    let pad_x = px(dpi, 20);
    let pad_y = px(dpi, 14);
    let sheet_l = pad_x;
    let sheet_r = (w - pad_x).max(sheet_l + 1);
    let sheet_t = body.top + pad_y;
    let max_sheet_b = (body.bottom - pad_y).max(sheet_t + 1);

    let mut hits = Vec::with_capacity(72);
    let mut edits = Vec::new();
    let mut rows = Vec::new();
    let mut shortcut_rows = Vec::new();
    let mut scroll_thumb = None;

    // Header: 7 floating tabs + close X
    let tab_h = px(dpi, 28);
    let tab_y = (hdr_h - tab_h) / 2;
    let tab_widths = match crate::ui_text::current_language() {
        DisplayLanguage::English => [68, 78, 90, 66, 60, 72, 58],
        DisplayLanguage::SimplifiedChinese => [52, 66, 52, 52, 52, 52, 52],
    };
    let mut tx = pad_x;
    for (i, &tw_dip) in tab_widths.iter().enumerate() {
        let tw = px(dpi, tw_dip);
        hits.push((Hit::Tab(i), r(tx, tab_y, tx + tw, tab_y + tab_h)));
        tx += tw + px(dpi, 6);
    }
    let close_s = px(dpi, 28);
    hits.push((
        Hit::Close,
        r(w - pad_x - close_s, tab_y, w - pad_x, tab_y + close_s),
    ));

    // Footer: Cancel + Apply
    let btn_h = px(dpi, 30);
    let btn_y = footer.top + (ftr_h - btn_h) / 2;
    let apply_w = px(dpi, 96);
    let cancel_w = px(dpi, 72);
    let apply_rc = r(w - pad_x - apply_w, btn_y, w - pad_x, btn_y + btn_h);
    let cancel_rc = r(
        apply_rc.left - px(dpi, 8) - cancel_w,
        btn_y,
        apply_rc.left - px(dpi, 8),
        btn_y + btn_h,
    );
    hits.push((Hit::Cancel, cancel_rc));
    hits.push((Hit::Apply, apply_rc));
    let sheet_hit_start = hits.len();

    let ctl_h = px(dpi, 30);
    let sw_w = px(dpi, 38);
    let sw_h = px(dpi, 22);
    let sel_w = px(dpi, 210);
    let sb_pad = if state.page == Page::General && state.draft.watermark.enabled {
        px(dpi, 10)
    } else {
        0
    };
    let in_r = sheet_r - px(dpi, 18) - sb_pad;
    let mut sheet = r(sheet_l, sheet_t, sheet_r, max_sheet_b);
    let mut grid_viewport = r(sheet_l, sheet_t, sheet_r, max_sheet_b);

    let push_row = |rows: &mut Vec<RECT>, y: &mut i32, rh: i32| {
        let rc = r(sheet_l, *y, sheet_r, *y + rh);
        rows.push(rc);
        *y += rh;
        rc
    };
    let cy = |row: RECT, ch: i32| row.top + ((row.bottom - row.top) - ch) / 2;

    match state.page {
        Page::General => {
            let mut y = sheet_t;
            let rh = px(dpi, 46);
            let r0 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::LangSelect,
                r(in_r - sel_w, cy(r0, ctl_h), in_r, cy(r0, ctl_h) + ctl_h),
            ));

            let r1 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::AutostartToggle,
                r(in_r - sw_w, cy(r1, sw_h), in_r, cy(r1, sw_h) + sw_h),
            ));

            let r2 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::CloseToTrayToggle,
                r(in_r - sw_w, cy(r2, sw_h), in_r, cy(r2, sw_h) + sw_h),
            ));

            let r3 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::FullscreenSelect,
                r(in_r - sel_w, cy(r3, ctl_h), in_r, cy(r3, ctl_h) + ctl_h),
            ));

            let r4 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::RedactToggle,
                r(in_r - sw_w, cy(r4, sw_h), in_r, cy(r4, sw_h) + sw_h),
            ));

            let r5 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::OpacityLockToggle,
                r(in_r - sw_w, cy(r5, sw_h), in_r, cy(r5, sw_h) + sw_h),
            ));

            let r6 = push_row(&mut rows, &mut y, rh);
            let s_top = cy(r6, sw_h);
            let single_rc = r(in_r - sw_w, s_top, in_r, s_top + sw_h);
            hits.push((Hit::RulerSingleToggle, single_rc));
            let vis_w = px(dpi, 134);
            let vis_r = single_rc.left - px(dpi, 96);
            hits.push((
                Hit::RulerVisSelect,
                r(vis_r - vis_w, cy(r6, ctl_h), vis_r, cy(r6, ctl_h) + ctl_h),
            ));
            let kind_w = px(dpi, 92);
            let kind_r = vis_r - vis_w - px(dpi, 8);
            hits.push((
                Hit::RulerKindSelect,
                r(
                    kind_r - kind_w,
                    cy(r6, ctl_h),
                    kind_r,
                    cy(r6, ctl_h) + ctl_h,
                ),
            ));

            let r7 = push_row(&mut rows, &mut y, rh);
            let cfg_w = px(dpi, 92);
            let bsw_rc = r(in_r - sw_w, cy(r7, sw_h), in_r, cy(r7, sw_h) + sw_h);
            let bcfg_r = bsw_rc.left - px(dpi, 10);
            hits.push((
                Hit::BeautifyConfig,
                r(bcfg_r - cfg_w, cy(r7, ctl_h), bcfg_r, cy(r7, ctl_h) + ctl_h),
            ));
            hits.push((Hit::BeautifyToggle, bsw_rc));

            let r8 = push_row(&mut rows, &mut y, rh);
            let sw_rc = r(in_r - sw_w, cy(r8, sw_h), in_r, cy(r8, sw_h) + sw_h);
            let wcfg_r = sw_rc.left - px(dpi, 10);
            hits.push((
                Hit::WmConfig,
                r(wcfg_r - cfg_w, cy(r8, ctl_h), wcfg_r, cy(r8, ctl_h) + ctl_h),
            ));
            hits.push((Hit::WmToggle, sw_rc));

            if state.draft.watermark.enabled {
                let r9 = push_row(&mut rows, &mut y, rh);
                let pos_w = px(dpi, 120);
                let pat_w = px(dpi, 210);
                hits.push((
                    Hit::WmPosSelect,
                    r(in_r - pos_w, cy(r9, ctl_h), in_r, cy(r9, ctl_h) + ctl_h),
                ));
                let pat_r = in_r - pos_w - px(dpi, 8);
                push_edit(
                    &mut edits,
                    EditSlot::WmPattern,
                    r(pat_r - pat_w, cy(r9, ctl_h), pat_r, cy(r9, ctl_h) + ctl_h),
                    dpi,
                );

                let r10 = push_row(&mut rows, &mut y, rh);
                let col_w = px(dpi, 36);
                let num_w = px(dpi, 66);
                hits.push((
                    Hit::WmColorPick,
                    r(in_r - col_w, cy(r10, ctl_h), in_r, cy(r10, ctl_h) + ctl_h),
                ));
                let op_r = in_r - col_w - px(dpi, 50);
                let op_rc = r(op_r - num_w, cy(r10, ctl_h), op_r, cy(r10, ctl_h) + ctl_h);
                push_edit(&mut edits, EditSlot::WmOpacity, op_rc, dpi);
                let sz_r = op_rc.left - px(dpi, 70);
                push_edit(
                    &mut edits,
                    EditSlot::WmSize,
                    r(sz_r - num_w, cy(r10, ctl_h), sz_r, cy(r10, ctl_h) + ctl_h),
                    dpi,
                );

                if state.draft.watermark.position == 0 {
                    let r11 = push_row(&mut rows, &mut y, rh);
                    let sy_rc = r(in_r - num_w, cy(r11, ctl_h), in_r, cy(r11, ctl_h) + ctl_h);
                    push_edit(&mut edits, EditSlot::WmStepY, sy_rc, dpi);
                    let sx_r = sy_rc.left - px(dpi, 50);
                    let sx_rc = r(sx_r - num_w, cy(r11, ctl_h), sx_r, cy(r11, ctl_h) + ctl_h);
                    push_edit(&mut edits, EditSlot::WmStepX, sx_rc, dpi);
                    let ang_r = sx_rc.left - px(dpi, 50);
                    push_edit(
                        &mut edits,
                        EditSlot::WmAngle,
                        r(ang_r - num_w, cy(r11, ctl_h), ang_r, cy(r11, ctl_h) + ctl_h),
                        dpi,
                    );
                }
            }
            sheet.bottom = y.min(max_sheet_b);
            scroll_thumb = apply_sheet_scroll(
                state.scroll,
                dpi,
                sheet_t,
                max_sheet_b,
                y,
                sheet_r,
                sheet_hit_start,
                &mut rows,
                &mut hits,
                &mut edits,
            );
        }
        Page::Shortcuts => {
            let sg = layout_shortcuts(
                state,
                dpi,
                sheet_l,
                sheet_t,
                sheet_r,
                max_sheet_b,
                &mut hits,
            );
            grid_viewport = sg.grid_viewport;
            shortcut_rows = sg.shortcut_rows;
            scroll_thumb = sg.scroll_thumb;
        }
        Page::Interactions => {
            let mut y = sheet_t;
            let r0 = push_row(&mut rows, &mut y, px(dpi, 48));
            hits.push((
                Hit::DblClickSelect,
                r(in_r - sel_w, cy(r0, ctl_h), in_r, cy(r0, ctl_h) + ctl_h),
            ));
            sheet.bottom = y;
        }
        Page::Naming => {
            let mut y = sheet_t;
            let rh = px(dpi, 46);
            let r0 = push_row(&mut rows, &mut y, rh);
            let rst_w = px(dpi, 58);
            let pre_w = px(dpi, 176);
            let rst_rc = r(in_r - rst_w, cy(r0, ctl_h), in_r, cy(r0, ctl_h) + ctl_h);
            let pre_r = rst_rc.left - px(dpi, 8);
            hits.push((
                Hit::NamingPresetSelect,
                r(pre_r - pre_w, cy(r0, ctl_h), pre_r, cy(r0, ctl_h) + ctl_h),
            ));
            hits.push((Hit::NamingReset, rst_rc));

            let field_w = px(dpi, 410);
            for slot in [EditSlot::NameSave, EditSlot::NameDrag, EditSlot::NameClip] {
                let row = push_row(&mut rows, &mut y, rh);
                push_edit(
                    &mut edits,
                    slot,
                    r(in_r - field_w, cy(row, ctl_h), in_r, cy(row, ctl_h) + ctl_h),
                    dpi,
                );
            }
            let r4 = push_row(&mut rows, &mut y, rh);
            let num_w = px(dpi, 84);
            push_edit(
                &mut edits,
                EditSlot::NameTitleLen,
                r(in_r - num_w, cy(r4, ctl_h), in_r, cy(r4, ctl_h) + ctl_h),
                dpi,
            );

            let r5 = push_row(&mut rows, &mut y, px(dpi, 72));
            let ch_h = px(dpi, 24);
            let row_a_y = r5.top + px(dpi, 9);
            let row_b_y = row_a_y + ch_h + px(dpi, 6);
            let widths_a = [56, 56, 82, 60, 64];
            let widths_b = [82, 94, 58, 48, 68];
            let mut cx = in_r;
            for i in (0..5).rev() {
                let cw = px(dpi, widths_a[i]);
                hits.push((Hit::NamingChip(i), r(cx - cw, row_a_y, cx, row_a_y + ch_h)));
                cx -= cw + px(dpi, 6);
            }
            let mut cx = in_r;
            for i in (0..5).rev() {
                let cw = px(dpi, widths_b[i]);
                hits.push((
                    Hit::NamingChip(5 + i),
                    r(cx - cw, row_b_y, cx, row_b_y + ch_h),
                ));
                cx -= cw + px(dpi, 6);
            }
            let _ = push_row(&mut rows, &mut y, rh);
            sheet.bottom = y;
        }
        Page::Cache | Page::Recycle => {
            let mut y = sheet_t;
            let rh = px(dpi, 48);
            let clr_w = px(dpi, 92);
            let sel_s = px(dpi, 114);
            let r0 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::CacheClear,
                r(in_r - clr_w, cy(r0, ctl_h), in_r, cy(r0, ctl_h) + ctl_h),
            ));
            let cd_r = in_r - clr_w - px(dpi, 8);
            hits.push((
                Hit::CacheDaysSelect,
                r(cd_r - sel_s, cy(r0, ctl_h), cd_r, cy(r0, ctl_h) + ctl_h),
            ));
            let cl_r = cd_r - sel_s - px(dpi, 8);
            hits.push((
                Hit::CacheLimitSelect,
                r(cl_r - sel_s, cy(r0, ctl_h), cl_r, cy(r0, ctl_h) + ctl_h),
            ));

            let r1 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::RecycleClear,
                r(in_r - clr_w, cy(r1, ctl_h), in_r, cy(r1, ctl_h) + ctl_h),
            ));
            let rd_r = in_r - clr_w - px(dpi, 8);
            hits.push((
                Hit::RecycleDaysSelect,
                r(rd_r - sel_s, cy(r1, ctl_h), rd_r, cy(r1, ctl_h) + ctl_h),
            ));
            let rl_r = rd_r - sel_s - px(dpi, 8);
            hits.push((
                Hit::RecycleLimitSelect,
                r(rl_r - sel_s, cy(r1, ctl_h), rl_r, cy(r1, ctl_h) + ctl_h),
            ));

            let r2 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::FavClear,
                r(in_r - clr_w, cy(r2, ctl_h), in_r, cy(r2, ctl_h) + ctl_h),
            ));
            let r3 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::HistoryClear,
                r(in_r - clr_w, cy(r3, ctl_h), in_r, cy(r3, ctl_h) + ctl_h),
            ));
            sheet.bottom = y;
        }
        Page::Network => {
            let mut y = sheet_t;
            let rh = px(dpi, 48);
            let r0 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::NetModeSelect,
                r(in_r - sel_w, cy(r0, ctl_h), in_r, cy(r0, ctl_h) + ctl_h),
            ));
            if state.draft.runtime_prefs.proxy.mode == ProxyMode::Custom {
                let r1 = push_row(&mut rows, &mut y, rh);
                let addr_w = px(dpi, 224);
                let proto_w = px(dpi, 96);
                let addr_rc = r(in_r - addr_w, cy(r1, ctl_h), in_r, cy(r1, ctl_h) + ctl_h);
                push_edit(&mut edits, EditSlot::NetAddress, addr_rc, dpi);
                hits.push((
                    Hit::NetProtoSelect,
                    r(
                        addr_rc.left - px(dpi, 8) - proto_w,
                        cy(r1, ctl_h),
                        addr_rc.left - px(dpi, 8),
                        cy(r1, ctl_h) + ctl_h,
                    ),
                ));
            }
            sheet.bottom = y;
        }
        Page::About => {
            let mut y = sheet_t;
            let rh = px(dpi, 48);
            let r0 = push_row(&mut rows, &mut y, rh);
            let chk_w = px(dpi, 96);
            hits.push((
                Hit::AboutCheckUpdate,
                r(in_r - chk_w, cy(r0, ctl_h), in_r, cy(r0, ctl_h) + ctl_h),
            ));

            if matches!(
                state.update,
                UpdateUi::Available(_)
                    | UpdateUi::Downloading(_)
                    | UpdateUi::ReadyToRestart(_)
                    | UpdateUi::Failed(_)
            ) {
                let band = push_row(&mut rows, &mut y, px(dpi, 44));
                if matches!(state.update, UpdateUi::Available(_)) {
                    let upd_w = px(dpi, 96);
                    hits.push((
                        Hit::AboutApplyUpdate,
                        r(in_r - upd_w, cy(band, ctl_h), in_r, cy(band, ctl_h) + ctl_h),
                    ));
                } else if matches!(state.update, UpdateUi::Failed(_)) {
                    let ret_w = px(dpi, 72);
                    hits.push((
                        Hit::AboutRetryUpdate,
                        r(in_r - ret_w, cy(band, ctl_h), in_r, cy(band, ctl_h) + ctl_h),
                    ));
                }
            }

            let r1 = push_row(&mut rows, &mut y, rh);
            hits.push((
                Hit::AboutAutoUpdateToggle,
                r(in_r - sw_w, cy(r1, sw_h), in_r, cy(r1, sw_h) + sw_h),
            ));

            let r2 = push_row(&mut rows, &mut y, rh);
            let open_w = px(dpi, 86);
            let log_w = px(dpi, 102);
            hits.push((
                Hit::AboutOpenDir,
                r(in_r - open_w, cy(r2, ctl_h), in_r, cy(r2, ctl_h) + ctl_h),
            ));
            hits.push((
                Hit::AboutLogSelect,
                r(
                    in_r - open_w - px(dpi, 8) - log_w,
                    cy(r2, ctl_h),
                    in_r - open_w - px(dpi, 8),
                    cy(r2, ctl_h) + ctl_h,
                ),
            ));

            let r3 = push_row(&mut rows, &mut y, rh);
            let gh_w = px(dpi, 86);
            hits.push((
                Hit::AboutGithub,
                r(in_r - gh_w, cy(r3, ctl_h), in_r, cy(r3, ctl_h) + ctl_h),
            ));
            sheet.bottom = y;
        }
    }

    Layout {
        dpi,
        header,
        footer,
        sheet,
        grid_viewport,
        hits,
        edits,
        rows,
        shortcut_rows,
        scroll_thumb,
    }
}
