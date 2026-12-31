//! Focused geometry and state-transition tests for the Preferences `Interactions` tab controls.
use super::{
    preferences_geometry::compute_layout,
    preferences_interactions_tab,
    preferences_layout::StorageStats,
    preferences_layout::{Draft, GeneralDraft, Hit, InteractionsDraft, Page, PrefsState},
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
            restart_for_update: None,
        },
    )
}

#[test]
fn interactions_three_cards_keep_all_rows_reachable_while_scrolling() {
    use super::preferences_theme::px;
    let controls: [&[Hit]; 12] = [
        &[Hit::DblClickSelect],
        &[Hit::QaAfterPin, Hit::QaAfterQuickAccess],
        &[
            Hit::QaCornerSelect,
            Hit::QaMaxCountSelect,
            Hit::QaAutoFoldSelect,
        ],
        &[
            Hit::QaHoverExpand,
            Hit::QaMirrorCaptures,
            Hit::QaCollectClipboard,
        ],
        &[
            Hit::EdgeHideLeft,
            Hit::EdgeHideRight,
            Hit::EdgeHideTop,
            Hit::EdgeHideBottom,
            Hit::EdgeHideToggle,
        ],
        &[Hit::OpacityLockToggle],
        &[
            Hit::RulerKindSelect,
            Hit::RulerVisSelect,
            Hit::RulerSingleToggle,
        ],
        &[
            Hit::WinCapModeClean,
            Hit::WinCapModeLegacy,
            Hit::WinCapShadowToggle,
        ],
        &[Hit::HideDesktopIconsToggle],
        &[Hit::RedactToggle],
        &[
            Hit::RedactStyleAutoFill,
            Hit::RedactStyleMosaic,
            Hit::RedactStyleSolid,
        ],
        &[Hit::AutoCopyOcrSelection],
    ];
    for dpi in [96, 120, 144, 192] {
        let mut state = sample_state();
        let client = RECT {
            right: px(dpi, 860),
            bottom: px(dpi, 580),
            ..Default::default()
        };
        let first = compute_layout(&state, client, dpi);
        assert_eq!(first.rows.len(), controls.len(), "rows @ {dpi}");
        for (&select, &toggle) in controls[2].iter().zip(controls[3]) {
            assert_eq!(
                first.rect_of(select).unwrap().right,
                first.rect_of(toggle).unwrap().right,
                "shelf columns @ {dpi}"
            );
        }
        assert_eq!(first.cards.len(), 3, "cards @ {dpi}");
        assert!(first.scroll_thumb.is_some(), "missing scroll @ {dpi}");
        assert_eq!(first.cards[0].top, first.sheet.top);
        for (card, (start, end)) in first.cards.iter().zip([(0, 3), (4, 8), (9, 11)]) {
            assert_eq!(card.top, first.rows[start].top, "card {start} @ {dpi}");
            assert_eq!(card.bottom, first.rows[end].bottom, "card {end} @ {dpi}");
            assert_eq!(
                card.bottom - card.top,
                (end + 1 - start) as i32 * px(dpi, 48)
            );
        }
        for pair in first.cards.windows(2) {
            assert_eq!(pair[1].top - pair[0].bottom, px(dpi, 12), "gap @ {dpi}");
        }
        assert!(first.rect_of(Hit::RedactStyleMosaic).is_none());
        state.scroll = i32::MAX;
        let last = compute_layout(&state, client, dpi);
        assert_eq!(last.cards[2].bottom, last.sheet.bottom, "bottom @ {dpi}");
        assert!(last.rect_of(Hit::DblClickSelect).is_none());
        for (index, &row_controls) in controls.iter().enumerate() {
            let lay = if index < 8 { &first } else { &last };
            let row = lay.rows[index];
            let mut right = row.left;
            for &hit in row_controls {
                let rc = lay
                    .rect_of(hit)
                    .unwrap_or_else(|| panic!("missing {hit:?} @ {dpi}"));
                assert!(
                    rc.top >= row.top && rc.bottom <= row.bottom,
                    "row {hit:?} @ {dpi}"
                );
                assert!(
                    rc.left >= right && rc.right <= row.right,
                    "overlap {hit:?} @ {dpi}"
                );
                assert_eq!(
                    lay.hit_test((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2),
                    Some(hit),
                    "{hit:?} @ {dpi}"
                );
                right = rc.right;
            }
        }
        for (lay, a, b) in [
            (&first, Hit::QaAfterPin, Hit::QaAfterQuickAccess),
            (&first, Hit::WinCapModeClean, Hit::WinCapModeLegacy),
            (&last, Hit::RedactStyleAutoFill, Hit::RedactStyleMosaic),
            (&last, Hit::RedactStyleMosaic, Hit::RedactStyleSolid),
        ] {
            let (a, b) = (lay.rect_of(a).unwrap(), lay.rect_of(b).unwrap());
            assert_eq!(
                (a.right, a.top, a.bottom),
                (b.left, b.top, b.bottom),
                "segment @ {dpi}"
            );
        }

        // A clipped control keeps its full shape, but only the visible part is clickable.
        for (hit, row, height, top_edge, viewport) in [
            (Hit::DblClickSelect, first.rows[0], 30, true, client),
            (
                Hit::RedactToggle,
                first.rows[9],
                22,
                false,
                RECT {
                    bottom: px(dpi, 548),
                    ..client
                },
            ),
        ] {
            let edge = if top_edge {
                first.sheet.top
            } else {
                compute_layout(&state, viewport, dpi).sheet.bottom
            };
            state.scroll = (row.top + row.bottom) / 2 - edge;
            let lay = compute_layout(&state, viewport, dpi);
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
        state.scroll = 0;
        for (page, expected) in [(Page::General, 8), (Page::Cache, 4)] {
            state.page = page;
            let lay = compute_layout(&state, client, dpi);
            assert_eq!(lay.rows.len(), expected, "{page:?} @ {dpi}");
            for &hit in controls.iter().copied().flatten() {
                assert!(
                    lay.rect_of(hit).is_none(),
                    "{hit:?} also on {page:?} @ {dpi}"
                );
            }
            if page == Page::General {
                let wm = lay.rect_of(Hit::WmToggle).unwrap();
                assert_eq!(wm.bottom - wm.top, px(dpi, 22), "watermark @ {dpi}");
                assert!(lay.rect_of(Hit::LangSelect).is_some());
                assert!(lay.rect_of(Hit::AiTrimMarginsToggle).is_some());
                assert!(lay.scroll_thumb.is_none(), "General must fit @ {dpi}");
            }
        }
    }
}

#[test]
fn interaction_dependencies_hide_only_optional_controls() {
    let mut state = sample_state();
    let client = RECT {
        left: 0,
        top: 0,
        right: 860,
        bottom: 580,
    };
    let initial = compute_layout(&state, client, 96);
    assert!(!state.draft.runtime_prefs.interactions.hide_desktop_icons);
    assert!(!state.draft.runtime_prefs.quick_access.collect_clipboard);
    for hit in [
        Hit::QaHoverExpand,
        Hit::QaMirrorCaptures,
        Hit::QaCollectClipboard,
    ] {
        assert!(preferences_interactions_tab::handle_hit(&mut state, hit));
    }
    assert!(!state.draft.runtime_prefs.quick_access.hover_expand);
    assert!(state.draft.runtime_prefs.quick_access.mirror_captures);
    assert!(state.draft.runtime_prefs.quick_access.collect_clipboard);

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
    for hit in [
        Hit::EdgeHideLeft,
        Hit::EdgeHideRight,
        Hit::EdgeHideTop,
        Hit::EdgeHideBottom,
    ] {
        assert!(off_lay.rect_of(hit).is_none(), "stale {hit:?}");
    }
    assert!(off_lay.rect_of(Hit::EdgeHideToggle).is_some());
    assert_eq!(initial.rows, off_lay.rows);
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::EdgeHideToggle
    ));
    assert!(!state.draft.runtime_prefs.interactions.edge_hide.bottom);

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
        Hit::WinCapModeClean
    ));
    assert!(compute_layout(&state, client, 96)
        .rect_of(Hit::WinCapShadowToggle)
        .is_some());
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::WinCapShadowToggle
    ));
    assert!(
        !state
            .draft
            .runtime_prefs
            .interactions
            .window_capture
            .soft_shadow
    );

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::HideDesktopIconsToggle
    ));
    assert!(state.draft.runtime_prefs.interactions.hide_desktop_icons);
    assert!(
        !state
            .draft
            .runtime_prefs
            .interactions
            .auto_copy_ocr_selection
    );
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::AutoCopyOcrSelection
    ));
    assert!(
        state
            .draft
            .runtime_prefs
            .interactions
            .auto_copy_ocr_selection
    );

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

    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::RedactStyleSolid
    ));
    assert_eq!(
        state.draft.runtime_prefs.interactions.redact_style,
        AutoRedactStyle::SolidBlack
    );
}

#[test]
fn quick_access_options_stay_together_for_both_capture_actions() {
    use super::preferences_quick_access::prepare_select;
    use otter_core::wave3_prefs::{AfterCaptureAction, AutoFoldTimeout, DockCorner};
    let mut state = sample_state();
    let client = RECT {
        right: 860,
        bottom: 580,
        ..Default::default()
    };
    let initial = compute_layout(&state, client, 96);
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::QaAfterQuickAccess
    ));
    let quick = compute_layout(&state, client, 96);
    assert_eq!(
        state.draft.runtime_prefs.quick_access.after_capture,
        AfterCaptureAction::QuickAccess
    );
    for (hit, len) in [
        (Hit::QaCornerSelect, 5),
        (Hit::QaMaxCountSelect, 10),
        (Hit::QaAutoFoldSelect, 4),
    ] {
        let rc = quick.rect_of(hit).unwrap();
        assert_eq!(initial.rect_of(hit), Some(rc), "moved {hit:?}");
        for i in 0..len {
            let menu = prepare_select(&state, hit).unwrap();
            assert_eq!(menu.items.len(), len, "{hit:?}");
            (menu.apply)(&mut state, i);
            assert_eq!(prepare_select(&state, hit).unwrap().current, i, "{hit:?}");
            let qa = state.draft.runtime_prefs.quick_access;
            match hit {
                Hit::QaCornerSelect => assert_eq!(qa.corner, DockCorner::ALL[i]),
                Hit::QaMaxCountSelect => assert_eq!(qa.max_count as usize, i + 1),
                Hit::QaAutoFoldSelect => assert_eq!(qa.auto_fold, AutoFoldTimeout::ALL[i]),
                _ => unreachable!(),
            }
        }
    }
    let settings = state.draft.runtime_prefs.quick_access;
    assert!(preferences_interactions_tab::handle_hit(
        &mut state,
        Hit::QaAfterPin
    ));
    let qa = state.draft.runtime_prefs.quick_access;
    assert_eq!(qa.after_capture, AfterCaptureAction::PinInPlace);
    assert_eq!(
        (qa.corner, qa.max_count, qa.auto_fold),
        (settings.corner, settings.max_count, settings.auto_fold)
    );
    assert_eq!(compute_layout(&state, client, 96).hits, initial.hits);

    state.draft.runtime_prefs.quick_access.max_count = 20;
    let legacy = prepare_select(&state, Hit::QaMaxCountSelect).unwrap();
    assert_eq!((legacy.current, legacy.items.len()), (10, 11));
    (legacy.apply)(&mut state, 10);
    assert_eq!(state.draft.runtime_prefs.quick_access.max_count, 20);
}
