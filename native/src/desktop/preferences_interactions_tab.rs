//! Layout, Direct2D chrome, ClearType text, and hit dispatch for the Preferences `Interactions` tab
//! and the Wave 2 workspace/capture rows mounted on `General`.
use super::{
    preferences_layout::{Hit, Layout, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_theme::*,
};
use crate::ui_text::text;
use otter_core::{
    pin_interaction_policy::PinDoubleClickAction,
    wave2_prefs::{AutoRedactStyle, WindowCaptureMode},
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct2D::ID2D1DCRenderTarget, Gdi::*},
};

/// The corner is a dependent row, not a hidden hit target in pin mode.
#[allow(clippy::too_many_arguments)]
pub(super) fn layout(
    state: &PrefsState,
    dpi: u32,
    sheet_l: i32,
    sheet_t: i32,
    sheet_r: i32,
    in_r: i32,
    rows: &mut Vec<RECT>,
    hits: &mut Vec<(Hit, RECT)>,
) -> i32 {
    let rh = px(dpi, 48);
    let ctl_h = px(dpi, 30);
    let sel_w = px(dpi, 210);
    let r0 = rect(sheet_l, sheet_t, sheet_r, sheet_t + rh);
    rows.push(r0);
    let top = r0.top + ((r0.bottom - r0.top) - ctl_h) / 2;
    hits.push((
        Hit::DblClickSelect,
        rect(in_r - sel_w, top, in_r, top + ctl_h),
    ));
    let action = rect(sheet_l, r0.bottom, sheet_r, r0.bottom + rh);
    rows.push(action);
    let mid = in_r - px(dpi, 114);
    let top = top + rh;
    hits.push((
        Hit::QaAfterPin,
        rect(mid - px(dpi, 114), top, mid, top + ctl_h),
    ));
    hits.push((Hit::QaAfterQuickAccess, rect(mid, top, in_r, top + ctl_h)));
    if state.draft.runtime_prefs.quick_access.after_capture
        == otter_core::wave3_prefs::AfterCaptureAction::QuickAccess
    {
        rows.push(rect(sheet_l, action.bottom, sheet_r, action.bottom + rh));
        hits.push((
            Hit::QaCornerSelect,
            rect(in_r - sel_w, top + rh, in_r, top + rh + ctl_h),
        ));
        action.bottom + rh
    } else {
        action.bottom
    }
}

/// Append Wave 2 workspace/capture/redaction rows onto `Page::General` (edge auto-hide with 4
/// directions, window capture mode + soft shadow, capture-time desktop icon hiding, redact style).
#[allow(clippy::too_many_arguments)]
pub(super) fn layout_general_extras(
    state: &PrefsState,
    dpi: u32,
    sheet_l: i32,
    y: &mut i32,
    sheet_r: i32,
    in_r: i32,
    rh: i32,
    rows: &mut Vec<RECT>,
    hits: &mut Vec<(Hit, RECT)>,
) {
    let ctl_h = px(dpi, 30);
    let sw_w = px(dpi, 38);
    let sw_h = px(dpi, 22);
    let gap = px(dpi, 8);
    let mut push = || {
        let rc = rect(sheet_l, *y, sheet_r, *y + rh);
        rows.push(rc);
        *y += rh;
        rc
    };
    let cy = |row: RECT, ch: i32| row.top + ((row.bottom - row.top) - ch) / 2;
    let extras = state.draft.runtime_prefs.interactions;

    // Edge auto-hide + 4 inline Left/Right/Top/Bottom chips when enabled
    let r_edge = push();
    let esw = rect(in_r - sw_w, cy(r_edge, sw_h), in_r, cy(r_edge, sw_h) + sw_h);
    hits.push((Hit::EdgeHideToggle, esw));
    if extras.edge_hide.enabled {
        let ch_w = px(dpi, 38);
        let ch_h = px(dpi, 24);
        let ch_t = cy(r_edge, ch_h);
        let mut right = esw.left - px(dpi, 12);
        for hit in [
            Hit::EdgeHideBottom,
            Hit::EdgeHideTop,
            Hit::EdgeHideRight,
            Hit::EdgeHideLeft,
        ] {
            hits.push((hit, rect(right - ch_w, ch_t, right, ch_t + ch_h)));
            right -= ch_w + px(dpi, 6);
        }
    }

    // Window capture mode (Clean rounded vs Legacy) + inline Soft shadow toggle when Clean
    let r_win = push();
    let mut right = in_r;
    if extras.window_capture.mode == WindowCaptureMode::Clean {
        let ssw = rect(right - sw_w, cy(r_win, sw_h), right, cy(r_win, sw_h) + sw_h);
        hits.push((Hit::WinCapShadowToggle, ssw));
        right = ssw.left - px(dpi, 84);
    }
    let seg_w = px(dpi, 108);
    let leg_rc = rect(
        right - seg_w,
        cy(r_win, ctl_h),
        right,
        cy(r_win, ctl_h) + ctl_h,
    );
    hits.push((Hit::WinCapModeLegacy, leg_rc));
    let cln_r = leg_rc.left - gap;
    hits.push((
        Hit::WinCapModeClean,
        rect(
            cln_r - seg_w,
            cy(r_win, ctl_h),
            cln_r,
            cy(r_win, ctl_h) + ctl_h,
        ),
    ));

    // Hide desktop icons while capturing/recording
    let r_icons = push();
    hits.push((
        Hit::HideDesktopIconsToggle,
        rect(
            in_r - sw_w,
            cy(r_icons, sw_h),
            in_r,
            cy(r_icons, sw_h) + sw_h,
        ),
    ));

    // Auto-redaction fill style (Auto-match fill / Mosaic / Solid black)
    let r_red = push();
    let r_w = px(dpi, 84);
    let mut rr = in_r;
    for hit in [
        Hit::RedactStyleSolid,
        Hit::RedactStyleMosaic,
        Hit::RedactStyleAutoFill,
    ] {
        hits.push((
            hit,
            rect(rr - r_w, cy(r_red, ctl_h), rr, cy(r_red, ctl_h) + ctl_h),
        ));
        rr -= r_w + gap;
    }
    super::preferences_ai_vision::layout_rows(dpi, sheet_l, y, sheet_r, in_r, rh, rows, hits);
}

pub(super) unsafe fn paint_d2d(
    rt: &ID2D1DCRenderTarget,
    state: &PrefsState,
    lay: &Layout,
    is_hot: &dyn Fn(Hit) -> bool,
    is_open: &dyn Fn(Hit) -> bool,
) {
    let dpi = lay.dpi;
    super::preferences_quick_access::paint_d2d(rt, state, lay, is_hot);
    if let Some(rc) = lay.rect_of(Hit::DblClickSelect) {
        draw_select_chrome(
            rt,
            rc,
            is_open(Hit::DblClickSelect),
            is_hot(Hit::DblClickSelect),
            false,
            dpi,
        );
    }
}

pub(super) unsafe fn paint_general_extras_d2d(
    rt: &ID2D1DCRenderTarget,
    state: &PrefsState,
    lay: &Layout,
    is_hot: &dyn Fn(Hit) -> bool,
) {
    let dpi = lay.dpi;
    let extras = state.draft.runtime_prefs.interactions;
    if let Some(rc) = lay.rect_of(Hit::EdgeHideToggle) {
        draw_switch(
            rt,
            rc,
            extras.edge_hide.enabled,
            is_hot(Hit::EdgeHideToggle),
            false,
            dpi,
        );
    }
    for (hit, active) in [
        (Hit::EdgeHideLeft, extras.edge_hide.left),
        (Hit::EdgeHideRight, extras.edge_hide.right),
        (Hit::EdgeHideTop, extras.edge_hide.top),
        (Hit::EdgeHideBottom, extras.edge_hide.bottom),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = if active {
                BtnKind::TabActive
            } else {
                BtnKind::Chip
            };
            draw_button_chrome(rt, rc, kind, is_hot(hit), false, dpi);
        }
    }
    for (hit, mode) in [
        (Hit::WinCapModeClean, WindowCaptureMode::Clean),
        (Hit::WinCapModeLegacy, WindowCaptureMode::Legacy),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = if extras.window_capture.mode == mode {
                BtnKind::TabActive
            } else {
                BtnKind::Secondary
            };
            draw_button_chrome(rt, rc, kind, is_hot(hit), false, dpi);
        }
    }
    if let Some(rc) = lay.rect_of(Hit::WinCapShadowToggle) {
        draw_switch(
            rt,
            rc,
            extras.window_capture.soft_shadow,
            is_hot(Hit::WinCapShadowToggle),
            false,
            dpi,
        );
    }
    if let Some(rc) = lay.rect_of(Hit::HideDesktopIconsToggle) {
        draw_switch(
            rt,
            rc,
            extras.hide_desktop_icons,
            is_hot(Hit::HideDesktopIconsToggle),
            false,
            dpi,
        );
    }
    for (hit, style) in [
        (Hit::RedactStyleAutoFill, AutoRedactStyle::AutoMatchFill),
        (Hit::RedactStyleMosaic, AutoRedactStyle::Mosaic),
        (Hit::RedactStyleSolid, AutoRedactStyle::SolidBlack),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = if extras.redact_style == style {
                BtnKind::TabActive
            } else {
                BtnKind::Secondary
            };
            draw_button_chrome(rt, rc, kind, is_hot(hit), false, dpi);
        }
    }
    super::preferences_ai_vision::paint_d2d(rt, state, lay, is_hot);
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.is_empty() {
        return;
    }
    let dbl_k = match state.draft.interactions.pin_interaction.double_click_action {
        PinDoubleClickAction::Minify => "preferences-dblclick-minify-opt",
        PinDoubleClickAction::CopyAndClose => "preferences-dblclick-copy-close",
        PinDoubleClickAction::Close => "preferences-dblclick-close",
        PinDoubleClickAction::ToggleActualSize => "preferences-dblclick-actual-size",
        PinDoubleClickAction::None => "preferences-dblclick-none",
    };
    c.title(
        rows[0],
        text("preferences-dblclick-title"),
        in_r - px(dpi, 224),
    );
    c.sel(Hit::DblClickSelect, text(dbl_k));
    super::preferences_quick_access::paint_text(c, state, 1);
}

pub(super) unsafe fn paint_general_extras_text(
    c: &TabTextCtx<'_>,
    state: &PrefsState,
    base: usize,
) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() < base + 4 {
        return;
    }
    let extras = state.draft.runtime_prefs.interactions;
    c.title(
        rows[base],
        text("preferences-edge-hide-title"),
        in_r - px(dpi, 250),
    );
    for (hit, key, active) in [
        (
            Hit::EdgeHideLeft,
            "preferences-edge-left",
            extras.edge_hide.left,
        ),
        (
            Hit::EdgeHideRight,
            "preferences-edge-right",
            extras.edge_hide.right,
        ),
        (
            Hit::EdgeHideTop,
            "preferences-edge-top",
            extras.edge_hide.top,
        ),
        (
            Hit::EdgeHideBottom,
            "preferences-edge-bottom",
            extras.edge_hide.bottom,
        ),
    ] {
        if let Some(rc) = c.lay.rect_of(hit) {
            draw_text(
                c.dc,
                c.fonts.small,
                rc,
                text(key),
                if active { SIGNAL } else { MUTED },
                DT_CENTER,
            );
        }
    }

    c.title(
        rows[base + 1],
        text("preferences-wincap-title"),
        in_r - px(dpi, 350),
    );
    c.btn(
        Hit::WinCapModeClean,
        text("preferences-wincap-clean"),
        if extras.window_capture.mode == WindowCaptureMode::Clean {
            TEXT
        } else {
            MUTED
        },
    );
    c.btn(
        Hit::WinCapModeLegacy,
        text("preferences-wincap-legacy"),
        if extras.window_capture.mode == WindowCaptureMode::Legacy {
            TEXT
        } else {
            MUTED
        },
    );
    if let Some(sw) = c.lay.rect_of(Hit::WinCapShadowToggle) {
        let rc = rect(
            sw.left - px(dpi, 76),
            rows[base + 1].top,
            sw.left - px(dpi, 8),
            rows[base + 1].bottom,
        );
        draw_text(
            c.dc,
            c.fonts.small,
            rc,
            text("preferences-wincap-shadow"),
            MUTED,
            DT_RIGHT,
        );
    }

    c.title(
        rows[base + 2],
        text("preferences-hide-desktop-icons"),
        in_r - px(dpi, 56),
    );

    c.title(
        rows[base + 3],
        text("preferences-redact-style-title"),
        in_r - px(dpi, 286),
    );
    for (hit, key, style) in [
        (
            Hit::RedactStyleAutoFill,
            "preferences-redact-style-autofill",
            AutoRedactStyle::AutoMatchFill,
        ),
        (
            Hit::RedactStyleMosaic,
            "preferences-redact-style-mosaic",
            AutoRedactStyle::Mosaic,
        ),
        (
            Hit::RedactStyleSolid,
            "preferences-redact-style-solid",
            AutoRedactStyle::SolidBlack,
        ),
    ] {
        c.btn(
            hit,
            text(key),
            if extras.redact_style == style {
                TEXT
            } else {
                MUTED
            },
        );
    }
    super::preferences_ai_vision::paint_text(c, state, base + 4);
}

pub(super) fn handle_hit(state: &mut PrefsState, hit: Hit) -> bool {
    let extras = &mut state.draft.runtime_prefs.interactions;
    match hit {
        Hit::EdgeHideToggle => extras.edge_hide.enabled = !extras.edge_hide.enabled,
        Hit::EdgeHideLeft => extras.edge_hide.left = !extras.edge_hide.left,
        Hit::EdgeHideRight => extras.edge_hide.right = !extras.edge_hide.right,
        Hit::EdgeHideTop => extras.edge_hide.top = !extras.edge_hide.top,
        Hit::EdgeHideBottom => extras.edge_hide.bottom = !extras.edge_hide.bottom,
        Hit::WinCapModeClean => extras.window_capture.mode = WindowCaptureMode::Clean,
        Hit::WinCapModeLegacy => extras.window_capture.mode = WindowCaptureMode::Legacy,
        Hit::WinCapShadowToggle => {
            extras.window_capture.soft_shadow = !extras.window_capture.soft_shadow;
        }
        Hit::HideDesktopIconsToggle => extras.hide_desktop_icons = !extras.hide_desktop_icons,
        Hit::RedactStyleAutoFill => extras.redact_style = AutoRedactStyle::AutoMatchFill,
        Hit::RedactStyleMosaic => extras.redact_style = AutoRedactStyle::Mosaic,
        Hit::RedactStyleSolid => extras.redact_style = AutoRedactStyle::SolidBlack,
        _ => {
            return super::preferences_quick_access::handle_hit(state, hit)
                || super::preferences_ai_vision::handle_hit(state, hit);
        }
    }
    true
}
