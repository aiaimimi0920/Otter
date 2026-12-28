//! Direct2D shape & control chrome painter for the six non-shortcut Preferences tabs (`General`,
//! `Interactions`, `Naming`, `Cache`, `Network`, `About`), with clipped sheet scroll support.
use super::{
    preferences_layout::{Hit, Layout, Page, PrefsState, UpdateUi, NAMING_CHIPS},
    preferences_theme::*,
};
use crate::display_language::DisplayLanguage;
use windows::Win32::{
    Foundation::RECT,
    Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F},
        ID2D1DCRenderTarget, D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ELLIPSE,
    },
};

pub(super) fn about_has_band(update: &UpdateUi) -> bool {
    matches!(
        update,
        UpdateUi::Available(_)
            | UpdateUi::Downloading(_)
            | UpdateUi::ReadyToRestart(_)
            | UpdateUi::Failed(_)
    )
}

#[derive(Clone, Copy)]
pub(super) struct AboutVersionXs {
    pub(super) ver_x: i32,
    pub(super) sep_x: i32,
    pub(super) lat_lbl_x: i32,
    pub(super) lat_val_x: i32,
    pub(super) pill: RECT,
}

pub(super) fn about_version_xs(row0: RECT, in_l: i32, dpi: u32) -> AboutVersionXs {
    // Changing the draft language does not relocalize labels until Apply.
    let english = crate::ui_text::current_language() == DisplayLanguage::English;
    let ver_x = in_l + px(dpi, if english { 58 } else { 38 });
    let sep_x = ver_x + px(dpi, 62);
    let lat_lbl_x = sep_x + px(dpi, 12);
    let lat_val_x = lat_lbl_x + px(dpi, if english { 44 } else { 32 });
    let pill_l = lat_val_x + px(dpi, 62);
    let pill_w = px(dpi, if english { 90 } else { 80 });
    let pill_h = px(dpi, 22);
    let pill_t = row0.top + ((row0.bottom - row0.top) - pill_h) / 2;
    AboutVersionXs {
        ver_x,
        sep_x,
        lat_lbl_x,
        lat_val_x,
        pill: RECT {
            left: pill_l,
            top: pill_t,
            right: pill_l + pill_w,
            bottom: pill_t + pill_h,
        },
    }
}

unsafe fn fill_dot(rt: &ID2D1DCRenderTarget, cx: f32, cy: f32, r: f32, hex: u32) {
    if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(hex, 1.0), None) {
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &b,
        );
    }
}

pub(super) unsafe fn paint_d2d(rt: &ID2D1DCRenderTarget, state: &PrefsState, lay: &Layout) {
    let dpi = lay.dpi;
    let multi_card = !lay.cards.is_empty();
    if !multi_card {
        fill_rr(rt, lay.sheet, pxf(dpi, 6.0), PANEL);
    }

    let clip = if multi_card {
        D2D_RECT_F {
            left: lay.sheet.left as f32,
            top: lay.sheet.top as f32,
            right: lay.sheet.right as f32,
            bottom: lay.sheet.bottom as f32,
        }
    } else {
        D2D_RECT_F {
            left: (lay.sheet.left + 1) as f32,
            top: (lay.sheet.top + 1) as f32,
            right: (lay.sheet.right - 1) as f32,
            bottom: (lay.sheet.bottom - 1) as f32,
        }
    };
    rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);

    if multi_card {
        for &card in &lay.cards {
            if card.bottom > lay.sheet.top && card.top < lay.sheet.bottom {
                fill_stroke_rr(rt, card, pxf(dpi, 6.0), PANEL, LINE, pxf(dpi, 1.0));
            }
        }
    }

    if state.page == Page::About && about_has_band(&state.update) && lay.rows.len() > 1 {
        let band = lay.rows[1];
        fill_rect(
            rt,
            RECT {
                left: lay.sheet.left + 1,
                top: band.top,
                right: lay.sheet.right - 1,
                bottom: band.bottom,
            },
            PANEL_SUB,
        );
    }
    for row in lay.rows.iter().skip(1) {
        let is_card_top = multi_card && lay.cards.iter().any(|c| c.top == row.top);
        if !is_card_top && row.top > lay.sheet.top && row.top < lay.sheet.bottom {
            draw_line(
                rt,
                row.left as f32 + 1.0,
                row.top as f32 + 0.5,
                row.right as f32 - 1.0,
                row.top as f32 + 0.5,
                DIVIDER,
                1.0,
            );
        }
    }
    for ep in &lay.edits {
        if !ep.visible {
            continue;
        }
        let focused = state.focused_edit == Some(ep.slot);
        let (border, width) = if focused {
            (focus_color(), pxf(dpi, 1.6))
        } else {
            (LINE, pxf(dpi, 1.0))
        };
        fill_stroke_rr(rt, ep.box_rc, pxf(dpi, 6.0), field_color(), border, width);
    }

    let is_hot = |h: Hit| state.hover == Some(h);
    let is_open = |h: Hit| state.open_select == Some(h);
    let draw_sel = |h: Hit| {
        if let Some(rc) = lay.rect_of(h) {
            draw_select_chrome(rt, rc, is_open(h), is_hot(h), false, dpi);
        }
    };

    match state.page {
        Page::General => {
            draw_sel(Hit::LangSelect);
            if let Some(rc) = lay.rect_of(Hit::AutostartToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.general.autostart.unwrap_or(false),
                    is_hot(Hit::AutostartToggle),
                    state.draft.general.autostart.is_none(),
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::CloseToTrayToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.runtime_prefs.close_to_tray,
                    is_hot(Hit::CloseToTrayToggle),
                    false,
                    dpi,
                );
            }
            draw_sel(Hit::FullscreenSelect);
            if let Some(rc) = lay.rect_of(Hit::RedactToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.interactions.pin_interaction.force_redaction,
                    is_hot(Hit::RedactToggle),
                    false,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::OpacityLockToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.interactions.opacity_floor_locked,
                    is_hot(Hit::OpacityLockToggle),
                    false,
                    dpi,
                );
            }
            draw_sel(Hit::RulerKindSelect);
            draw_sel(Hit::RulerVisSelect);
            if let Some(rc) = lay.rect_of(Hit::RulerSingleToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.interactions.rulers.single,
                    is_hot(Hit::RulerSingleToggle),
                    false,
                    dpi,
                );
            }
            super::preferences_interactions_tab::paint_general_extras_d2d(rt, state, lay, &is_hot);
            if let Some(rc) = lay.rect_of(Hit::BeautifyConfig) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::BeautifyConfig),
                    false,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::BeautifyToggle) {
                let on = state
                    .draft
                    .general
                    .beautify_template
                    .as_ref()
                    .is_some_and(|t| t.enabled);
                draw_switch(rt, rc, on, is_hot(Hit::BeautifyToggle), false, dpi);
            }
            if let Some(rc) = lay.rect_of(Hit::WmConfig) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::WmConfig),
                    false,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::WmToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.watermark.enabled,
                    is_hot(Hit::WmToggle),
                    false,
                    dpi,
                );
            }
        }
        Page::Interactions => {
            super::preferences_interactions_tab::paint_d2d(rt, state, lay, &is_hot, &is_open);
        }
        Page::Naming => {
            draw_sel(Hit::NamingPresetSelect);
            if let Some(rc) = lay.rect_of(Hit::NamingReset) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::NamingReset),
                    false,
                    dpi,
                );
            }
            for i in 0..NAMING_CHIPS.len() {
                if let Some(rc) = lay.rect_of(Hit::NamingChip(i)) {
                    draw_button_chrome(
                        rt,
                        rc,
                        BtnKind::Chip,
                        is_hot(Hit::NamingChip(i)),
                        false,
                        dpi,
                    );
                }
            }
            super::preferences_vault::paint_d2d(rt, state, lay, &is_hot);
        }
        Page::Cache | Page::Recycle => {
            for h in [
                Hit::CacheLimitSelect,
                Hit::CacheDaysSelect,
                Hit::RecycleLimitSelect,
                Hit::RecycleDaysSelect,
                Hit::QaMaxCountSelect,
                Hit::QaAutoFoldSelect,
            ] {
                draw_sel(h);
            }
            let stats = &state.draft.storage_stats;
            let clears = state.draft.storage_clears;
            let buttons = [
                (
                    Hit::CacheClear,
                    false,
                    stats.profile_dir.is_none() || stats.temp_files == 0,
                ),
                (Hit::RecycleClear, clears.recycle, stats.recycle_count == 0),
                (Hit::FavClear, clears.favorites, stats.favorite_count == 0),
                (Hit::HistoryClear, clears.history, stats.history_count == 0),
            ];
            for (h, danger, dis) in buttons {
                if let Some(rc) = lay.rect_of(h) {
                    draw_button_chrome(
                        rt,
                        rc,
                        if danger {
                            BtnKind::Danger
                        } else {
                            BtnKind::Secondary
                        },
                        is_hot(h),
                        dis,
                        dpi,
                    );
                }
            }
        }
        Page::Network => {
            draw_sel(Hit::NetModeSelect);
            draw_sel(Hit::NetProtoSelect);
        }
        Page::About => {
            let in_l = lay.sheet.left + px(dpi, 18);
            let in_r = lay.sheet.right - px(dpi, 18);
            if let Some(&row0) = lay.rows.first() {
                let xs = about_version_xs(row0, in_l, dpi);
                if matches!(
                    state.update,
                    UpdateUi::Checking
                        | UpdateUi::UpToDate(_)
                        | UpdateUi::Available(_)
                        | UpdateUi::Downloading(_)
                        | UpdateUi::ReadyToRestart(_)
                ) {
                    let cy = (row0.top + row0.bottom) as f32 * 0.5;
                    let half = pxf(dpi, 7.0);
                    let sx = xs.sep_x as f32 + 0.5;
                    draw_line(rt, sx, cy - half, sx, cy + half, LINE, pxf(dpi, 1.0));
                }
                if matches!(state.update, UpdateUi::UpToDate(_)) {
                    fill_stroke_rr(
                        rt,
                        xs.pill,
                        pxf(dpi, 4.0),
                        SIGNAL_SOFT,
                        SIGNAL_LINE,
                        pxf(dpi, 1.0),
                    );
                    draw_check(
                        rt,
                        xs.pill.left as f32 + pxf(dpi, 12.0),
                        (xs.pill.top + xs.pill.bottom) as f32 * 0.5,
                        pxf(dpi, 3.6),
                        focus_color(),
                        dpi,
                    );
                }
            }
            if about_has_band(&state.update) && lay.rows.len() > 1 {
                let band = lay.rows[1];
                let cy = (band.top + band.bottom) as f32 * 0.5;
                match &state.update {
                    UpdateUi::Available(_) => {
                        fill_dot(
                            rt,
                            in_l as f32 + pxf(dpi, 4.0),
                            cy,
                            pxf(dpi, 3.5),
                            focus_color(),
                        );
                        let ax0 = (in_l + px(dpi, 76)) as f32;
                        let ax1 = (in_l + px(dpi, 90)) as f32;
                        let ah = pxf(dpi, 3.2);
                        let w = pxf(dpi, 1.4);
                        draw_line(rt, ax0, cy, ax1, cy, SIGNAL_LINE, w);
                        draw_line(rt, ax1 - ah, cy - ah, ax1, cy, SIGNAL_LINE, w);
                        draw_line(rt, ax1 - ah, cy + ah, ax1, cy, SIGNAL_LINE, w);
                    }
                    UpdateUi::Downloading(_) | UpdateUi::ReadyToRestart(_) => {
                        let tr_h = px(dpi, 6);
                        let tr_t = band.top + ((band.bottom - band.top) - tr_h) / 2;
                        let track = RECT {
                            left: in_l + px(dpi, 122),
                            top: tr_t,
                            right: in_l + px(dpi, 362),
                            bottom: tr_t + tr_h,
                        };
                        let rad = tr_h as f32 * 0.5;
                        fill_rr(rt, track, rad, CONTROL_HOVER);
                        let frac = if matches!(state.update, UpdateUi::ReadyToRestart(_)) {
                            1.0
                        } else {
                            0.62
                        };
                        let fw = ((track.right - track.left) as f32 * frac).round() as i32;
                        fill_rr(
                            rt,
                            RECT {
                                right: (track.left + fw).max(track.left + tr_h),
                                ..track
                            },
                            rad,
                            focus_color(),
                        );
                        let bh = px(dpi, 30);
                        let bt = band.top + ((band.bottom - band.top) - bh) / 2;
                        let st_rc = RECT {
                            left: in_r - px(dpi, 88),
                            top: bt,
                            right: in_r,
                            bottom: bt + bh,
                        };
                        draw_button_chrome(rt, st_rc, BtnKind::Secondary, false, true, dpi);
                    }
                    UpdateUi::Failed(_) => {
                        fill_dot(rt, in_l as f32 + pxf(dpi, 4.0), cy, pxf(dpi, 3.5), DANGER);
                    }
                    _ => {}
                }
            }
            if let Some(rc) = lay.rect_of(Hit::AboutApplyUpdate) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Primary,
                    is_hot(Hit::AboutApplyUpdate),
                    false,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::AboutRetryUpdate) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::AboutRetryUpdate),
                    false,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::AboutCheckUpdate) {
                let busy = matches!(
                    state.update,
                    UpdateUi::Checking | UpdateUi::Downloading(_) | UpdateUi::ReadyToRestart(_)
                );
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::AboutCheckUpdate),
                    busy,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::AboutAutoUpdateToggle) {
                draw_switch(
                    rt,
                    rc,
                    state.draft.runtime_prefs.auto_update,
                    is_hot(Hit::AboutAutoUpdateToggle),
                    false,
                    dpi,
                );
            }
            draw_sel(Hit::AboutLogSelect);
            if let Some(rc) = lay.rect_of(Hit::AboutOpenDir) {
                let dis = state.draft.storage_stats.profile_dir.is_none();
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::AboutOpenDir),
                    dis,
                    dpi,
                );
            }
            if let Some(rc) = lay.rect_of(Hit::AboutGithub) {
                draw_button_chrome(
                    rt,
                    rc,
                    BtnKind::Secondary,
                    is_hot(Hit::AboutGithub),
                    false,
                    dpi,
                );
            }
        }
        Page::Shortcuts => {}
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
    if !multi_card {
        stroke_rr(rt, lay.sheet, pxf(dpi, 6.0), LINE, pxf(dpi, 1.0));
    }
}
