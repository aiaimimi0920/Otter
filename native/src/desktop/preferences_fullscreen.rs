//! General card: a single row of explicit policies. Changing shortcut presets must
//! never change this independent choice.
use super::{
    preferences_layout::{Hit, Layout, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_theme::*,
};
use crate::{
    shortcut_policy::{Fullscreen, Scope},
    ui_text::text,
};
use windows::Win32::{Foundation::RECT, Graphics::Direct2D::ID2D1DCRenderTarget};

const CHOICES: [(&str, Fullscreen); 3] = [
    (
        "preferences-fullscreen-off",
        Fullscreen {
            enabled: false,
            scope: Scope::GamesOnly,
        },
    ),
    (
        "preferences-fullscreen-games",
        Fullscreen {
            enabled: true,
            scope: Scope::GamesOnly,
        },
    ),
    (
        "preferences-fullscreen-all",
        Fullscreen {
            enabled: true,
            scope: Scope::AllFullscreen,
        },
    ),
];

fn selected(fs: Fullscreen) -> usize {
    match (fs.enabled, fs.scope) {
        (false, _) => 0,
        (true, Scope::GamesOnly) => 1,
        (true, Scope::AllFullscreen) => 2,
    }
}

pub(super) fn choose(state: &mut PrefsState, index: usize) {
    if let Some(&(_, policy)) = CHOICES.get(index) {
        state.draft.shortcuts.fullscreen = policy;
    }
}

pub(super) fn layout(dpi: u32, row: RECT, right: i32, hits: &mut Vec<(Hit, RECT)>) {
    let h = px(dpi, 30);
    let top = row.top + (row.bottom - row.top - h) / 2;
    let edges = [298, 226, 120, 0].map(|v| right - px(dpi, v));
    for (i, edge) in edges.windows(2).enumerate() {
        hits.push((Hit::Fullscreen(i), rect(edge[0], top, edge[1], top + h)));
    }
}

pub(super) unsafe fn paint_d2d(rt: &ID2D1DCRenderTarget, state: &PrefsState, lay: &Layout) {
    let active = selected(state.draft.shortcuts.fullscreen);
    if let (Some(a), Some(b)) = (
        lay.rect_of(Hit::Fullscreen(0)),
        lay.rect_of(Hit::Fullscreen(2)),
    ) {
        draw_segment_track(
            rt,
            RECT {
                right: b.right,
                ..a
            },
            lay.dpi,
        );
    }
    for i in 0..CHOICES.len() {
        let hit = Hit::Fullscreen(i);
        if let Some(rc) = lay.rect_of(hit) {
            draw_button_chrome(
                rt,
                rc,
                BtnKind::Segment(active == i),
                state.hover == Some(hit),
                false,
                lay.dpi,
            );
        }
    }
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState) {
    let active = selected(state.draft.shortcuts.fullscreen);
    for (i, (key, _)) in CHOICES.iter().enumerate() {
        c.btn(Hit::Fullscreen(i), text(key), segment_ink(active == i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_segments_round_trip_policies_and_cover_every_pixel() {
        for (i, (_, policy)) in CHOICES.into_iter().enumerate() {
            assert_eq!(selected(policy), i);
        }
        assert_eq!(
            selected(Fullscreen {
                enabled: false,
                scope: Scope::AllFullscreen
            }),
            0
        );
        for dpi in [96, 120, 144, 168, 192] {
            let mut hits = vec![];
            layout(dpi, rect(0, 0, 1000, px(dpi, 54)), 1000, &mut hits);
            assert_eq!(hits.len(), 3);
            assert_eq!(hits[0].1.left, 1000 - px(dpi, 298));
            assert_eq!(hits[2].1.right, 1000);
            for pair in hits.windows(2) {
                assert_eq!(pair[0].1.right, pair[1].1.left);
                assert_eq!(pair[0].1.top, pair[1].1.top);
                assert_eq!(pair[0].1.bottom, pair[1].1.bottom);
            }
        }
    }
}
