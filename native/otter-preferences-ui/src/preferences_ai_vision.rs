//! Single compact AI Coding visual token optimization row mounted at the bottom of
//! `Preferences -> General` Card 2. Zero declarative prose.
use super::{
    preferences_layout::{Hit, Layout, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_theme::*,
};
use crate::ui_text::text;
use otter_core::wave3_prefs::AiMaxLongEdge;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::Gdi::DT_RIGHT;

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_rows(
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
    let cy = |row: RECT, ch: i32| row.top + ((row.bottom - row.top) - ch) / 2;
    let row = rect(sheet_l, *y, sheet_r, *y + rh);
    rows.push(row);
    *y += rh;

    let sw_rc = rect(in_r - sw_w, cy(row, sw_h), in_r, cy(row, sw_h) + sw_h);
    hits.push((Hit::AiTrimMarginsToggle, sw_rc));

    let mut right = sw_rc.left - px(dpi, 84);
    for (hit, w_dip) in [
        (Hit::AiEdgeCompact1092, 92),
        (Hit::AiEdgeOptimal1568, 108),
        (Hit::AiEdgeOriginal, 56),
    ] {
        let w = px(dpi, w_dip);
        hits.push((
            hit,
            rect(right - w, cy(row, ctl_h), right, cy(row, ctl_h) + ctl_h),
        ));
        right -= w;
    }
}

pub(super) unsafe fn paint_d2d(
    rt: &ID2D1DCRenderTarget,
    state: &PrefsState,
    lay: &Layout,
    is_hot: &dyn Fn(Hit) -> bool,
) {
    let dpi = lay.dpi;
    let ai = state.draft.runtime_prefs.ai_vision;
    if let (Some(first), Some(last)) = (
        lay.rect_of(Hit::AiEdgeOriginal),
        lay.rect_of(Hit::AiEdgeCompact1092),
    ) {
        draw_segment_track(
            rt,
            RECT {
                right: last.right,
                ..first
            },
            dpi,
        );
    }
    for (hit, mode) in [
        (Hit::AiEdgeOriginal, AiMaxLongEdge::Original),
        (Hit::AiEdgeOptimal1568, AiMaxLongEdge::Optimal1568),
        (Hit::AiEdgeCompact1092, AiMaxLongEdge::Compact1092),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = BtnKind::Segment(ai.max_long_edge == mode);
            draw_button_chrome(rt, rc, kind, is_hot(hit), false, dpi);
        }
    }
    if let Some(rc) = lay.rect_of(Hit::AiTrimMarginsToggle) {
        draw_switch(
            rt,
            rc,
            ai.trim_solid_margins,
            is_hot(Hit::AiTrimMarginsToggle),
            false,
            dpi,
        );
    }
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState, base: usize) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() <= base {
        return;
    }
    let ai = state.draft.runtime_prefs.ai_vision;
    c.title(
        rows[base],
        text("preferences-ai-vision-title"),
        in_r - px(dpi, 400),
    );
    for (hit, key, mode) in [
        (
            Hit::AiEdgeOriginal,
            "preferences-ai-edge-original",
            AiMaxLongEdge::Original,
        ),
        (
            Hit::AiEdgeOptimal1568,
            "preferences-ai-edge-1568",
            AiMaxLongEdge::Optimal1568,
        ),
        (
            Hit::AiEdgeCompact1092,
            "preferences-ai-edge-1092",
            AiMaxLongEdge::Compact1092,
        ),
    ] {
        c.btn(hit, text(key), segment_ink(ai.max_long_edge == mode));
    }
    if let Some(sw) = c.lay.rect_of(Hit::AiTrimMarginsToggle) {
        let rc = rect(
            sw.left - px(dpi, 78),
            rows[base].top,
            sw.left - px(dpi, 8),
            rows[base].bottom,
        );
        draw_text(
            c.dc,
            c.fonts.small,
            rc,
            text("preferences-ai-trim-label"),
            MUTED,
            DT_RIGHT,
        );
    }
}

pub(super) fn handle_hit(state: &mut PrefsState, hit: Hit) -> bool {
    let ai = &mut state.draft.runtime_prefs.ai_vision;
    match hit {
        Hit::AiEdgeOriginal => ai.max_long_edge = AiMaxLongEdge::Original,
        Hit::AiEdgeOptimal1568 => ai.max_long_edge = AiMaxLongEdge::Optimal1568,
        Hit::AiEdgeCompact1092 => ai.max_long_edge = AiMaxLongEdge::Compact1092,
        Hit::AiTrimMarginsToggle => ai.trim_solid_margins = !ai.trim_solid_margins,
        _ => return false,
    }
    true
}
