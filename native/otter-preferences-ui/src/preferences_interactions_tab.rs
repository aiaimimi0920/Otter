//! Chrome, text and actions for the pin/capture, desktop and privacy cards in Interactions.
use super::{
    preferences_layout::{Hit, Layout, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_theme::*,
};
use crate::ui_text::text;
use otter_core::{
    pin_interaction_policy::PinDoubleClickAction,
    pixel_rulers::{Kind, Visibility},
    wave2_prefs::{AutoRedactStyle, WindowCaptureMode},
    wave3_prefs::AfterCaptureAction,
};
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_RIGHT};

#[path = "preferences_interactions_geometry.rs"]
mod geometry;
pub(super) use geometry::layout;

/// Share selection state between the separate Direct2D and ClearType passes.
fn segments(state: &PrefsState, mut render: impl FnMut(&[(Hit, &'static str, bool)])) {
    let action = state.draft.runtime_prefs.quick_access.after_capture;
    let extras = state.draft.runtime_prefs.interactions;
    let mode = extras.window_capture.mode;
    let style = extras.redact_style;
    render(&[
        (
            Hit::QaAfterPin,
            "preferences-qa-after-pin",
            action == AfterCaptureAction::PinInPlace,
        ),
        (
            Hit::QaAfterQuickAccess,
            "preferences-qa-after-quick-access",
            action == AfterCaptureAction::QuickAccess,
        ),
    ]);
    render(&[
        (
            Hit::WinCapModeClean,
            "preferences-wincap-clean",
            mode == WindowCaptureMode::Clean,
        ),
        (
            Hit::WinCapModeLegacy,
            "preferences-wincap-legacy",
            mode == WindowCaptureMode::Legacy,
        ),
    ]);
    render(&[
        (
            Hit::RedactStyleAutoFill,
            "preferences-redact-style-autofill",
            style == AutoRedactStyle::AutoMatchFill,
        ),
        (
            Hit::RedactStyleMosaic,
            "preferences-redact-style-mosaic",
            style == AutoRedactStyle::Mosaic,
        ),
        (
            Hit::RedactStyleSolid,
            "preferences-redact-style-solid",
            style == AutoRedactStyle::SolidBlack,
        ),
    ]);
}

pub(super) unsafe fn paint_d2d(
    rt: &ID2D1DCRenderTarget,
    state: &PrefsState,
    lay: &Layout,
    is_hot: &dyn Fn(Hit) -> bool,
    is_open: &dyn Fn(Hit) -> bool,
) {
    let dpi = lay.dpi;
    let extras = state.draft.runtime_prefs.interactions;
    let prefs = &state.draft.interactions;
    let qa = state.draft.runtime_prefs.quick_access;
    for hit in [
        Hit::DblClickSelect,
        Hit::QaCornerSelect,
        Hit::QaMaxCountSelect,
        Hit::QaAutoFoldSelect,
        Hit::RulerKindSelect,
        Hit::RulerVisSelect,
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            draw_select_chrome(rt, rc, is_open(hit), is_hot(hit), false, dpi);
        }
    }
    for (hit, on) in [
        (Hit::QaHoverExpand, qa.hover_expand),
        (Hit::QaMirrorCaptures, qa.mirror_captures),
        (Hit::QaCollectClipboard, qa.collect_clipboard),
        (Hit::EdgeHideToggle, extras.edge_hide.enabled),
        (Hit::OpacityLockToggle, prefs.opacity_floor_locked),
        (Hit::RulerSingleToggle, prefs.rulers.single),
        (Hit::WinCapShadowToggle, extras.window_capture.soft_shadow),
        (Hit::HideDesktopIconsToggle, extras.hide_desktop_icons),
        (Hit::AutoCopyOcrSelection, extras.auto_copy_ocr_selection),
        (Hit::RedactToggle, prefs.pin_interaction.force_redaction),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            draw_switch(rt, rc, on, is_hot(hit), false, dpi);
        }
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
    segments(state, |group| {
        let (Some(first), Some(last)) = (
            lay.rect_of(group[0].0),
            lay.rect_of(group[group.len() - 1].0),
        ) else {
            return;
        };
        draw_segment_track(
            rt,
            rect(first.left, first.top, last.right, first.bottom),
            dpi,
        );
        for &(hit, _, active) in group {
            if let Some(rc) = lay.rect_of(hit) {
                draw_button_chrome(rt, rc, BtnKind::Segment(active), is_hot(hit), false, dpi);
            }
        }
    });
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() < 12 {
        return;
    }
    for (row, key, reserve) in [
        (0, "preferences-dblclick-title", 244),
        (1, "preferences-qa-after-capture-title", 242),
        (4, "preferences-edge-hide-title", 324),
        (5, "preferences-opacity-floor", 56),
        (6, "preferences-ruler-defaults", 476),
        (7, "preferences-wincap-title", 390),
        (8, "preferences-hide-desktop-icons", 160),
        (9, "preferences-force-redaction", 56),
        (10, "preferences-redact-style-title", 320),
        (11, "preferences-auto-copy-ocr", 56),
    ] {
        c.title(rows[row], text(key), in_r - px(dpi, reserve));
    }
    let dbl_k = match state.draft.interactions.pin_interaction.double_click_action {
        PinDoubleClickAction::Minify => "preferences-dblclick-minify-opt",
        PinDoubleClickAction::CopyAndClose => "preferences-dblclick-copy-close",
        PinDoubleClickAction::Close => "preferences-dblclick-close",
        PinDoubleClickAction::ToggleActualSize => "preferences-dblclick-actual-size",
        PinDoubleClickAction::None => "preferences-dblclick-none",
    };
    c.sel(Hit::DblClickSelect, text(dbl_k));
    super::preferences_quick_access::paint_text(c, state, rows[2]);

    let rulers = &state.draft.interactions.rulers;
    let kind = match rulers.kind {
        Kind::Line => "preferences-ruler-line",
        Kind::Angle => "preferences-ruler-angle",
    };
    let visibility = match rulers.visibility {
        Visibility::Measuring => "preferences-ruler-vis-measuring",
        Visibility::Always => "preferences-ruler-vis-always",
        Visibility::Export => "preferences-ruler-vis-export",
    };
    c.sel(Hit::RulerKindSelect, text(kind));
    c.sel(Hit::RulerVisSelect, text(visibility));
    for (hit, key, width) in [
        (
            Hit::HideDesktopIconsToggle,
            if state.draft.runtime_prefs.interactions.hide_desktop_icons {
                "preferences-icons-hide"
            } else {
                "preferences-icons-keep"
            },
            102,
        ),
        (Hit::RulerSingleToggle, "preferences-ruler-single", 132),
        (Hit::WinCapShadowToggle, "preferences-wincap-shadow", 102),
    ] {
        if let Some(sw) = c.lay.rect_of(hit) {
            let rc = rect(
                sw.left - px(dpi, width),
                sw.top,
                sw.left - px(dpi, 8),
                sw.bottom,
            );
            draw_text(c.dc, c.fonts.small, rc, text(key), MUTED, DT_RIGHT);
        }
    }

    let extras = state.draft.runtime_prefs.interactions;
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

    segments(state, |group| {
        for &(hit, key, active) in group {
            c.btn(hit, text(key), segment_ink(active));
        }
    });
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
        Hit::AutoCopyOcrSelection => {
            extras.auto_copy_ocr_selection = !extras.auto_copy_ocr_selection
        }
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
