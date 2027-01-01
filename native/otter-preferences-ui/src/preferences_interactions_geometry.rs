//! Three fixed-height interaction cards. The owner scrolls rows, card edges and hits together.
use super::super::{
    preferences_layout::{Hit, PrefsState},
    preferences_paint_tabs_text::rect,
    preferences_quick_access,
    preferences_theme::px,
};
use otter_core::wave2_prefs::WindowCaptureMode;
use windows::Win32::Foundation::RECT;

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn layout(
    state: &PrefsState,
    dpi: u32,
    sheet_l: i32,
    sheet_t: i32,
    card_r: i32,
    in_r: i32,
    rows: &mut Vec<RECT>,
    hits: &mut Vec<(Hit, RECT)>,
    cards: &mut Vec<RECT>,
) -> i32 {
    let rh = px(dpi, 48);
    let gap = px(dpi, 12);
    let start = rows.len();
    let mut y = sheet_t;
    for count in [4, 5, 3] {
        let top = y;
        for _ in 0..count {
            rows.push(rect(sheet_l, y, card_r, y + rh));
            y += rh;
        }
        cards.push(rect(sheet_l, top, card_r, y));
        y += gap;
    }

    let rows = &rows[start..];
    let control = |index: usize, right: i32, w: i32, h: i32| {
        let height = px(dpi, h);
        let top = rows[index].top + (rh - height) / 2;
        rect(right - px(dpi, w), top, right, top + height)
    };
    let switch = |index| control(index, in_r, 38, 22);
    let segments = |hits: &mut Vec<_>, index, right: i32, width: i32, group: &[Hit]| {
        let first = right - group.len() as i32 * px(dpi, width);
        for (i, &hit) in group.iter().enumerate() {
            let edge = first + (i as i32 + 1) * px(dpi, width);
            hits.push((hit, control(index, edge, width, 30)));
        }
    };

    hits.push((Hit::DblClickSelect, control(0, in_r, 230, 30)));
    segments(
        hits,
        1,
        in_r,
        114,
        &[Hit::QaAfterPin, Hit::QaAfterQuickAccess],
    );
    preferences_quick_access::layout(dpi, rows[2], rows[3], in_r, hits);

    let interactions = state.draft.runtime_prefs.interactions;
    let edge = switch(4);
    if interactions.edge_hide.enabled {
        let right = edge.left - gap;
        for (i, hit) in [
            Hit::EdgeHideLeft,
            Hit::EdgeHideRight,
            Hit::EdgeHideTop,
            Hit::EdgeHideBottom,
        ]
        .into_iter()
        .enumerate()
        {
            hits.push((
                hit,
                control(4, right - (3 - i as i32) * px(dpi, 66), 60, 24),
            ));
        }
    }
    hits.push((Hit::EdgeHideToggle, edge));
    hits.push((Hit::OpacityLockToggle, switch(5)));

    let single = switch(6);
    let visibility = control(6, single.left - px(dpi, 140), 176, 30);
    hits.push((
        Hit::RulerKindSelect,
        control(6, visibility.left - px(dpi, 8), 98, 30),
    ));
    hits.push((Hit::RulerVisSelect, visibility));
    hits.push((Hit::RulerSingleToggle, single));

    let clean = interactions.window_capture.mode == WindowCaptureMode::Clean;
    let shadow = switch(7);
    let right = if clean {
        shadow.left - px(dpi, 110)
    } else {
        in_r
    };
    segments(
        hits,
        7,
        right,
        114,
        &[Hit::WinCapModeClean, Hit::WinCapModeLegacy],
    );
    if clean {
        hits.push((Hit::WinCapShadowToggle, shadow));
    }
    hits.push((Hit::HideDesktopIconsToggle, switch(8)));

    hits.push((Hit::RedactToggle, switch(9)));
    segments(
        hits,
        10,
        in_r,
        102,
        &[
            Hit::RedactStyleAutoFill,
            Hit::RedactStyleMosaic,
            Hit::RedactStyleSolid,
        ],
    );
    hits.push((Hit::AutoCopyOcrSelection, switch(11)));
    y - gap
}
