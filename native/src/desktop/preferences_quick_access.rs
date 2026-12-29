//! Quick Access settings stay together even when Pin in place is the default action.
use super::{
    preferences_layout::{Hit, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_selects::{with_current, Selection},
    preferences_theme::*,
};
use crate::ui_text::{format1, text};
use otter_core::wave3_prefs::{AfterCaptureAction, AutoFoldTimeout, DockCorner};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::DT_RIGHT};

fn fold_label_key(fold: AutoFoldTimeout) -> &'static str {
    match fold {
        AutoFoldTimeout::Seconds5 => "preferences-qa-fold-5s",
        AutoFoldTimeout::Seconds8 => "preferences-qa-fold-8s",
        AutoFoldTimeout::Seconds15 => "preferences-qa-fold-15s",
        AutoFoldTimeout::Never => "preferences-qa-fold-never",
    }
}

// Label space (including a trailing gap) and select width in DIP, in reading order.
const FIELDS: [(Hit, &str, i32, i32); 3] = [
    (Hit::QaCornerSelect, "preferences-qa-position", 72, 148),
    (Hit::QaMaxCountSelect, "preferences-qa-max-label", 48, 84),
    (Hit::QaAutoFoldSelect, "preferences-qa-fold-label", 84, 108),
];

pub(super) fn layout(dpi: u32, row: RECT, in_r: i32, hits: &mut Vec<(Hit, RECT)>) {
    let h = px(dpi, 30);
    let top = row.top + (row.bottom - row.top - h) / 2;
    let gap = px(dpi, 16);
    let width: i32 = FIELDS
        .iter()
        .map(|&(_, _, label, w)| px(dpi, label) + px(dpi, w))
        .sum();
    let mut x = in_r - width - (FIELDS.len() as i32 - 1) * gap;
    for (hit, _, label, w) in FIELDS {
        let left = x + px(dpi, label);
        let right = left + px(dpi, w);
        hits.push((hit, rect(left, top, right, top + h)));
        x = right + gap;
    }
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState, row: RECT) {
    let (dpi, qa) = (c.dpi, state.draft.runtime_prefs.quick_access);
    for (hit, key, label, _) in FIELDS {
        if let Some(rc) = c.lay.rect_of(hit) {
            let left = rc.left - px(dpi, label);
            if hit == Hit::QaCornerSelect {
                c.title(row, text("preferences-qa-config-title"), left - px(dpi, 12));
            }
            let caption = rect(left, row.top, rc.left - px(dpi, 8), row.bottom);
            draw_text(c.dc, c.fonts.small, caption, text(key), MUTED, DT_RIGHT);
        }
    }
    c.sel(Hit::QaCornerSelect, text(corner_key(qa.corner)));
    let max_val = format1(
        "preferences-qa-max-value",
        "count",
        qa.max_count.to_string(),
    );
    c.sel(Hit::QaMaxCountSelect, &max_val);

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
            // Older profiles accept up to 20. Keep their actual selection until changed
            // explicitly, without offering other values above the new ten-item limit.
            let current = state.draft.runtime_prefs.quick_access.max_count;
            let vals = with_current(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], current);
            let items: Vec<String> = vals
                .iter()
                .map(|n| format1("preferences-qa-max-value", "count", n.to_string()))
                .collect();
            let cur = vals.iter().position(|&v| v == current)?;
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
