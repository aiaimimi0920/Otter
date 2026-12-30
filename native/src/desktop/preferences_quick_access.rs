//! Quick Access settings stay together even when Pin in place is the default action.
use super::{
    preferences_layout::{Hit, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_selects::{with_current, Selection},
    preferences_theme::*,
};
use crate::ui_text::{format1, text};
use otter_core::wave3_prefs::{AfterCaptureAction, AutoFoldTimeout, DockCorner};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::DT_LEFT};

fn fold_label_key(fold: AutoFoldTimeout) -> &'static str {
    match fold {
        AutoFoldTimeout::Seconds5 => "preferences-qa-fold-5s",
        AutoFoldTimeout::Seconds8 => "preferences-qa-fold-8s",
        AutoFoldTimeout::Seconds15 => "preferences-qa-fold-15s",
        AutoFoldTimeout::Never => "preferences-qa-fold-never",
    }
}

// Both rows share column edges. The position label needs a wider select than a count.
const FIELDS: [(Hit, &str, Hit, &str, i32, i32); 3] = [
    (
        Hit::QaCornerSelect,
        "preferences-qa-position",
        Hit::QaHoverExpand,
        "preferences-qa-hover-expand",
        200,
        132,
    ),
    (
        Hit::QaMaxCountSelect,
        "preferences-qa-max-label",
        Hit::QaMirrorCaptures,
        "preferences-qa-mirror",
        144,
        86,
    ),
    (
        Hit::QaAutoFoldSelect,
        "preferences-qa-fold-label",
        Hit::QaCollectClipboard,
        "preferences-qa-clipboard",
        184,
        96,
    ),
];

pub(super) fn layout(dpi: u32, row: RECT, behavior: RECT, in_r: i32, hits: &mut Vec<(Hit, RECT)>) {
    let gap = px(dpi, 24);
    let mut right = in_r - FIELDS.iter().map(|f| px(dpi, f.4)).sum::<i32>() - 2 * gap;
    for (hit, _, toggle, _, width, w) in FIELDS {
        right += px(dpi, width);
        for (target, band, cw, ch) in [(hit, row, w, 30), (toggle, behavior, 38, 22)] {
            let h = px(dpi, ch);
            let top = band.top + (band.bottom - band.top - h) / 2;
            hits.push((target, rect(right - px(dpi, cw), top, right, top + h)));
        }
        right += gap;
    }
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState, row: RECT) {
    let (dpi, qa) = (c.dpi, state.draft.runtime_prefs.quick_access);
    for (hit, key, toggle, label, width, _) in FIELDS {
        for (target, caption, band, title) in [
            (hit, key, row, "preferences-qa-config-title"),
            (toggle, label, c.lay.rows[3], "preferences-qa-behavior"),
        ] {
            let Some(rc) = c.lay.rect_of(target) else {
                continue;
            };
            let left = rc.right - px(dpi, width);
            if hit == Hit::QaCornerSelect {
                c.title(band, text(title), left - px(dpi, 12));
            }
            let bounds = rect(left, band.top, rc.left - px(dpi, 8), band.bottom);
            draw_text(c.dc, c.fonts.small, bounds, text(caption), MUTED, DT_LEFT);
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
        Hit::QaHoverExpand => qa.hover_expand = !qa.hover_expand,
        Hit::QaMirrorCaptures => qa.mirror_captures = !qa.mirror_captures,
        Hit::QaCollectClipboard => qa.collect_clipboard = !qa.collect_clipboard,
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
        DockCorner::TopCenter => "preferences-qa-top-center",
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
