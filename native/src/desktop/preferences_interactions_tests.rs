//! Focused geometry and state-transition tests for the Preferences `Interactions` tab controls.
use super::{
    preferences_geometry::compute_layout,
    preferences_interactions_tab,
    preferences_layout::{Draft, GeneralDraft, Hit, InteractionsDraft, Page, PrefsState},
    preferences_layout::{StorageClears, StorageStats},
};
use crate::{
    app_settings_document::LocalRuntimePrefs, cache_policy,
    desktop::export::watermark::Settings as WatermarkSettings, file_naming_settings,
    session_library::recycle::policy, shortcut_policy,
};
use otter_core::wave2_prefs::{AutoRedactStyle, WindowCaptureMode};
use windows::Win32::Foundation::RECT;

fn sample_state() -> PrefsState {
    PrefsState::new(
        Page::Interactions,
        Draft {
            general: GeneralDraft::default(),
            watermark: WatermarkSettings::default(),
            interactions: InteractionsDraft::default(),
            naming: file_naming_settings::Settings::default(),
            cache: cache_policy::Policy::default(),
            recycle: policy::Policy::default(),
            shortcuts: shortcut_policy::Policy::default(),
            runtime_prefs: LocalRuntimePrefs::default(),
            storage_stats: StorageStats::default(),
            storage_clears: StorageClears::default(),
            restart_for_update: None,
        },
    )
}

fn check_sheet_edges(state: &mut PrefsState) {
    use super::preferences_theme::px;
    for dpi in [96, 120, 144, 192] {
        let client = RECT {
            right: px(dpi, 860),
            bottom: px(dpi, 580),
            ..Default::default()
        };
        state.scroll = 0;
        let first = compute_layout(state, client, dpi);
        let wm = first.rect_of(Hit::WmToggle).unwrap();
        assert_eq!(wm.bottom - wm.top, px(dpi, 22), "watermark switch @ {dpi}");
        assert_eq!(
            first.rows[9].bottom, first.sheet.bottom,
            "watermark row @ {dpi}"
        );
        state.scroll = i32::MAX;
        let last = compute_layout(state, client, dpi);
        assert_eq!(
            last.cards[0].bottom, last.sheet.top,
            "stray card edge @ {dpi}"
        );
        assert_eq!(last.cards[1].bottom, last.sheet.bottom);
        for (hit, height, top_edge) in [
            (Hit::LangSelect, 30, true),
            (Hit::EdgeHideToggle, 22, false),
        ] {
            let row = first.rows[if top_edge { 1 } else { 10 }];
            let edge = if top_edge {
                first.sheet.top
            } else {
                first.sheet.bottom
            };
            state.scroll = (row.top + row.bottom) / 2 - edge;
            let lay = compute_layout(state, client, dpi);
            let rc = lay.rect_of(hit).unwrap();
            assert_eq!(
                rc.bottom - rc.top,
                px(dpi, height),
                "{hit:?} squashed @ {dpi}"
            );
            let x = (rc.left + rc.right) / 2;
            let (found, anchor) = lay.hit_at(x, edge - i32::from(!top_edge)).unwrap();
            assert_eq!(found, hit);
            assert_eq!(
                (anchor.top, anchor.bottom),
                (rc.top.max(lay.sheet.top), rc.bottom.min(lay.sheet.bottom))
            );
            assert_eq!(lay.hit_test(x, edge - i32::from(top_edge)), None);
            let apply = lay.rect_of(Hit::Apply).unwrap();
            assert_eq!(
                lay.hit_test(apply.left + 1, apply.top + 1),
                Some(Hit::Apply)
            );
        }
    }
}

#[test]
fn interactions_tab_keeps_gestures_and_general_hosts_wave2_workspace_controls() {
    let mut state = sample_state();
    let client = RECT {
        left: 0,
        top: 0,
        right: 860,
        bottom: 580,
    };
    let ilay = compute_layout(&state, client, 96);
    assert_eq!(ilay.rows.len(), 2);
    let pin = ilay.rect_of(Hit::QaAfterPin).unwrap();
    let quick = ilay.rect_of(Hit::QaAfterQuickAccess).unwrap();
    assert_eq!((pin.right, pin.top), (quick.left, quick.top));
    assert!(ilay.rect_of(Hit::QaCornerSelect).is_none());
    assert!(ilay.rect_of(Hit::QaAutoFoldSelect).is_none());
    assert!(ilay.rect_of(Hit::QaMaxCountSelect).is_none());
    assert!(ilay.rect_of(Hit::DblClickSelect).is_some());
    assert!(ilay.rect_of(Hit::EdgeHideToggle).is_none());

    state.page = Page::General;
    check_sheet_edges(&mut state);
    state.scroll = 260;
    let lay = compute_layout(&state, client, 96);
    assert_eq!(lay.rows.len(), 15);
    for hit in [
        Hit::EdgeHideToggle,
        Hit::EdgeHideLeft,
        Hit::EdgeHideRight,
        Hit::EdgeHideTop,
        Hit::EdgeHideBottom,
        Hit::WinCapModeClean,
        Hit::WinCapModeLegacy,
        Hit::WinCapShadowToggle,
        Hit::HideDesktopIconsToggle,
        Hit::RedactStyleAutoFill,
        Hit::RedactStyleMosaic,
        Hit::RedactStyleSolid,
    ] {
        assert!(lay.rect_of(hit).is_some(), "missing {hit:?}");
    }
    for hit in [
        Hit::QaAfterPin,
        Hit::QaAfterQuickAccess,
        Hit::QaMaxCountSelect,
        Hit::QaCornerSelect,
        Hit::QaAutoFoldSelect,
    ] {
        assert!(lay.rect_of(hit).is_none(), "unexpected {hit:?}");
    }

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::EdgeHideBottom
    ));
    assert!(!state.draft.runtime_prefs.interactions.edge_hide.bottom);

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::EdgeHideToggle
    ));
    let off_lay = compute_layout(&state, client, 96);
    assert!(off_lay.rect_of(Hit::EdgeHideLeft).is_none());

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::WinCapModeLegacy
    ));
    assert_eq!(
        state.draft.runtime_prefs.interactions.window_capture.mode,
        WindowCaptureMode::Legacy
    );
    assert!(compute_layout(&state, client, 96)
        .rect_of(Hit::WinCapShadowToggle)
        .is_none());

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::HideDesktopIconsToggle
    ));
    assert!(state.draft.runtime_prefs.interactions.hide_desktop_icons);

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::RedactStyleAutoFill
    ));
    assert_eq!(
        state.draft.runtime_prefs.interactions.redact_style,
        AutoRedactStyle::AutoMatchFill
    );
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::RedactStyleMosaic
    ));
    assert_eq!(
        state.draft.runtime_prefs.interactions.redact_style,
        AutoRedactStyle::Mosaic
    );

    state.page = Page::Cache;
    state.scroll = 0;
    let cache = compute_layout(&state, client, 96);
    assert!(cache.rect_of(Hit::QaMaxCountSelect).is_some());
    assert!(cache.rect_of(Hit::QaAutoFoldSelect).is_some());
    assert!(cache.rect_of(Hit::QaAfterPin).is_none());
    assert!(cache.rect_of(Hit::QaCornerSelect).is_none());
    state.page = Page::Interactions;
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::QaAfterQuickAccess
    ));
    let expanded = compute_layout(&state, client, 96);
    assert_eq!(expanded.rows.len(), 3);
    assert!(expanded.rect_of(Hit::QaCornerSelect).unwrap().top > quick.bottom);
    use otter_core::wave3_prefs::DockCorner;
    let corners =
        super::preferences_quick_access::prepare_select(&state, Hit::QaCornerSelect).unwrap();
    (corners.apply)(
        &mut state,
        DockCorner::ALL
            .iter()
            .position(|&c| c == DockCorner::BottomLeft)
            .unwrap(),
    );
    assert_eq!(
        state.draft.runtime_prefs.quick_access.after_capture,
        otter_core::wave3_prefs::AfterCaptureAction::QuickAccess
    );
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::QaAfterPin
    ));
    assert_eq!(
        state.draft.runtime_prefs.quick_access.after_capture,
        otter_core::wave3_prefs::AfterCaptureAction::PinInPlace
    );
    assert!(compute_layout(&state, client, 96)
        .rect_of(Hit::QaCornerSelect)
        .is_none());
    assert_eq!(
        state.draft.runtime_prefs.quick_access.corner,
        DockCorner::BottomLeft
    );
}
