//! Capture action and conditional position in Interactions; capacity and auto-fold in Cache.
use super::{
    preferences_layout::{Hit, Layout, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_selects::Selection,
    preferences_theme::*,
};
use crate::ui_text::{format1, text};
use otter_core::wave3_prefs::{AfterCaptureAction, AutoFoldTimeout, MAX_MAX_COUNT, MIN_MAX_COUNT};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct2D::ID2D1DCRenderTarget, Gdi::*},
};

fn fold_label_key(fold: AutoFoldTimeout) -> &'static str {
    match fold {
        AutoFoldTimeout::Seconds5 => "preferences-qa-fold-5s",
        AutoFoldTimeout::Seconds8 => "preferences-qa-fold-8s",
        AutoFoldTimeout::Seconds15 => "preferences-qa-fold-15s",
        AutoFoldTimeout::Never => "preferences-qa-fold-never",
    }
}

pub(super) fn layout_cache(dpi: u32, row: RECT, in_r: i32, hits: &mut Vec<(Hit, RECT)>) {
    let h = px(dpi, 30);
    let top = row.top + (row.bottom - row.top - h) / 2;
    let left = in_r - px(dpi, 108);
    hits.push((Hit::QaAutoFoldSelect, rect(left, top, in_r, top + h)));
    let right = left - px(dpi, 86);
    hits.push((
        Hit::QaMaxCountSelect,
        rect(right - px(dpi, 86), top, right, top + h),
    ));
}

pub(super) unsafe fn paint_d2d(
    rt: &ID2D1DCRenderTarget,
    state: &PrefsState,
    lay: &Layout,
    is_hot: &dyn Fn(Hit) -> bool,
) {
    let dpi = lay.dpi;
    let qa = state.draft.runtime_prefs.quick_access;
    let (Some(pin), Some(quick)) = (
        lay.rect_of(Hit::QaAfterPin),
        lay.rect_of(Hit::QaAfterQuickAccess),
    ) else {
        return;
    };
    let track = rect(pin.left, pin.top, quick.right, pin.bottom);
    fill_stroke_rr(rt, track, pxf(dpi, 6.), PANEL_SUB, LINE, pxf(dpi, 1.));
    for (hit, mode) in [
        (Hit::QaAfterPin, AfterCaptureAction::PinInPlace),
        (Hit::QaAfterQuickAccess, AfterCaptureAction::QuickAccess),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = if qa.after_capture == mode {
                BtnKind::TabActive
            } else {
                BtnKind::TabIdle
            };
            let pad = px(dpi, 2);
            let inner = rect(rc.left + pad, rc.top + pad, rc.right - pad, rc.bottom - pad);
            draw_button_chrome(rt, inner, kind, is_hot(hit), false, dpi);
        }
    }
    let hit = Hit::QaCornerSelect;
    if let Some(rc) = lay.rect_of(hit) {
        draw_select_chrome(
            rt,
            rc,
            state.open_select == Some(hit),
            is_hot(hit),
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
    let qa = state.draft.runtime_prefs.quick_access;
    c.title(
        rows[base],
        text("preferences-qa-after-capture-title"),
        in_r - px(dpi, 242),
    );
    if let Some(row) = rows.get(base + 1) {
        c.title(*row, text("preferences-qa-position"), in_r - px(dpi, 224));
        c.sel(Hit::QaCornerSelect, text(corner_key(qa.corner)));
    }
    c.btn(
        Hit::QaAfterPin,
        text("preferences-qa-after-pin"),
        if qa.after_capture == AfterCaptureAction::PinInPlace {
            TEXT
        } else {
            MUTED
        },
    );
    c.btn(
        Hit::QaAfterQuickAccess,
        text("preferences-qa-after-quick-access"),
        if qa.after_capture == AfterCaptureAction::QuickAccess {
            TEXT
        } else {
            MUTED
        },
    );
}

pub(super) unsafe fn paint_cache(c: &TabTextCtx<'_>, state: &PrefsState, row: RECT) {
    let (dpi, qa) = (c.dpi, state.draft.runtime_prefs.quick_access);
    c.title(
        row,
        text("preferences-qa-config-title"),
        c.in_r - px(dpi, 354),
    );
    if let Some(max_rc) = c.lay.rect_of(Hit::QaMaxCountSelect) {
        let lbl_rc = rect(
            max_rc.left - px(dpi, 68),
            row.top,
            max_rc.left - px(dpi, 8),
            row.bottom,
        );
        draw_text(
            c.dc,
            c.fonts.small,
            lbl_rc,
            text("preferences-qa-max-label"),
            MUTED,
            DT_RIGHT,
        );
    }
    let max_val = format1(
        "preferences-qa-max-value",
        "count",
        qa.max_count.to_string(),
    );
    c.sel(Hit::QaMaxCountSelect, &max_val);

    if let Some(fold_rc) = c.lay.rect_of(Hit::QaAutoFoldSelect) {
        let lbl_rc = rect(
            fold_rc.left - px(dpi, 78),
            row.top,
            fold_rc.left - px(dpi, 8),
            row.bottom,
        );
        draw_text(
            c.dc,
            c.fonts.small,
            lbl_rc,
            text("preferences-qa-fold-label"),
            MUTED,
            DT_RIGHT,
        );
    }
    c.sel(Hit::QaAutoFoldSelect, text(fold_label_key(qa.auto_fold)));
}

pub(super) fn handle_hit(state: &mut PrefsState, hit: Hit) -> bool {
    let qa = &mut state.draft.runtime_prefs.quick_access;
    match hit {
        Hit::QaAfterPin => qa.after_capture = AfterCaptureAction::PinInPlace,
        Hit::QaAfterQuickAccess => qa.after_capture = AfterCaptureAction::QuickAccess,
        _ => return false,
    }
    true
}

use otter_core::wave3_prefs::DockCorner;
fn corner_key(corner: DockCorner) -> &'static str {
    match corner {
        DockCorner::BottomRight => "preferences-qa-bottom-right",
        DockCorner::BottomLeft => "preferences-qa-bottom-left",
        DockCorner::TopRight => "preferences-qa-top-right",
        DockCorner::TopLeft => "preferences-qa-top-left",
    }
}
pub(super) fn prepare_select(state: &PrefsState, hit: Hit) -> Option<Selection> {
    match hit {
        Hit::QaCornerSelect => Some(Selection {
            items: DockCorner::ALL
                .iter()
                .map(|&v| text(corner_key(v)).into())
                .collect(),
            current: DockCorner::ALL
                .iter()
                .position(|&v| v == state.draft.runtime_prefs.quick_access.corner)?,
            apply: Box::new(|state, idx| {
                state.draft.runtime_prefs.quick_access.corner = DockCorner::ALL[idx]
            }),
        }),
        Hit::QaMaxCountSelect => {
            let vals: Vec<u8> = (MIN_MAX_COUNT..=MAX_MAX_COUNT).collect();
            let items: Vec<String> = vals
                .iter()
                .map(|n| format1("preferences-qa-max-value", "count", n.to_string()))
                .collect();
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.runtime_prefs.quick_access.max_count)
                .unwrap_or(0);
            Some(Selection {
                items,
                current: cur,
                apply: Box::new(move |state, idx| {
                    state.draft.runtime_prefs.quick_access.max_count = vals[idx];
                }),
            })
        }
        Hit::QaAutoFoldSelect => {
            let vals = AutoFoldTimeout::ALL;
            let items: Vec<String> = vals
                .iter()
                .map(|&v| text(fold_label_key(v)).into())
                .collect();
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.runtime_prefs.quick_access.auto_fold)
                .unwrap_or(1);
            Some(Selection {
                items,
                current: cur,
                apply: Box::new(move |state, idx| {
                    state.draft.runtime_prefs.quick_access.auto_fold = vals[idx];
                }),
            })
        }
        _ => None,
    }
}
