//! Focused tests for W3-6 Preferences rows: Naming Vault Markdown export and General AI Vision.
use super::{
    preferences_ai_vision,
    preferences_geometry::compute_layout,
    preferences_layout::StorageStats,
    preferences_layout::{Draft, GeneralDraft, Hit, InteractionsDraft, Page, PrefsState},
    preferences_vault,
    preferences_window::create_window,
};
use crate::{
    app_settings_document::LocalRuntimePrefs, cache_policy, file_naming_settings,
    session_library::recycle::policy, shortcut_policy,
    watermark_settings::Settings as WatermarkSettings,
};
use otter_core::wave3_prefs::{
    AiMaxLongEdge, VaultImageFormat, VAULT_PRESET_MARKDOWN, VAULT_PRESET_OBSIDIAN,
};
use windows::Win32::Foundation::{HWND, POINT, RECT};

fn sample_draft() -> Draft {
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
    }
}

#[test]
fn naming_vault_rows_and_general_ai_vision_row_fit_and_toggle_cleanly() {
    let client = RECT {
        left: 0,
        top: 0,
        right: 860,
        bottom: 580,
    };
    let mut state = PrefsState::new(Page::Naming, sample_draft());
    state.scroll = compute_layout(&state, client, 96).scroll_thumb.unwrap().2;
    assert!(state.scroll > 0);
    let nlay = compute_layout(&state, client, 96);
    assert_eq!(nlay.rows.len(), 9);
    for hit in [
        Hit::VaultBrowse,
        Hit::VaultPresetObsidian,
        Hit::VaultPresetMarkdown,
        Hit::VaultFmtPng,
        Hit::VaultFmtWebp,
    ] {
        let rc = nlay.rect_of(hit).expect("missing vault hit");
        assert!(rc.right <= nlay.sheet.right && rc.bottom <= nlay.sheet.bottom);
        assert_eq!(
            nlay.hit_test((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2),
            Some(hit)
        );
    }
    assert_eq!(
        preferences_vault::handle_hit(&mut state, Hit::VaultPresetMarkdown),
        Some(super::preferences_layout::EditSlot::VaultTemplate)
    );
    assert_eq!(
        state.draft.runtime_prefs.vault_export.template,
        VAULT_PRESET_MARKDOWN
    );
    assert_eq!(
        preferences_vault::handle_hit(&mut state, Hit::VaultPresetObsidian),
        Some(super::preferences_layout::EditSlot::VaultTemplate)
    );
    assert_eq!(
        state.draft.runtime_prefs.vault_export.template,
        VAULT_PRESET_OBSIDIAN
    );
    preferences_vault::handle_hit(&mut state, Hit::VaultFmtWebp);
    assert_eq!(
        state.draft.runtime_prefs.vault_export.format,
        VaultImageFormat::Webp
    );

    state.page = Page::General;
    state.scroll = 0;
    let glay = compute_layout(&state, client, 96);
    assert_eq!(glay.rows.len(), 8);
    assert!(glay.scroll_thumb.is_none());
    for hit in [
        Hit::AiEdgeOriginal,
        Hit::AiEdgeOptimal1568,
        Hit::AiEdgeCompact1092,
        Hit::AiTrimMarginsToggle,
    ] {
        let rc = glay.rect_of(hit).expect("missing AI control");
        assert!(
            rc.top >= glay.sheet.top && rc.bottom <= glay.sheet.bottom,
            "{hit:?}"
        );
        assert_eq!(
            glay.hit_test((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2),
            Some(hit)
        );
    }
    assert_eq!(
        state.draft.runtime_prefs.ai_vision.max_long_edge,
        AiMaxLongEdge::Optimal1568
    );
    assert!(state.draft.runtime_prefs.ai_vision.trim_solid_margins);
    assert!(preferences_ai_vision::handle_hit(
        &mut state,
        Hit::AiEdgeCompact1092
    ));
    assert_eq!(
        state.draft.runtime_prefs.ai_vision.max_long_edge,
        AiMaxLongEdge::Compact1092
    );
    assert!(preferences_ai_vision::handle_hit(
        &mut state,
        Hit::AiTrimMarginsToggle
    ));
    assert!(!state.draft.runtime_prefs.ai_vision.trim_solid_margins);
}

#[test]
fn preferences_parse_draft_rejects_invalid_vault_dir_and_focuses_naming() {
    otter_desktop_kit::private_desktop::with_private_desktop(|| unsafe {
        let (hwnd, host) = create_window(
            HWND::default(),
            Page::Naming,
            Some(POINT { x: 400, y: 300 }),
            sample_draft(),
        )
        .unwrap();
        let _window = otter_desktop_kit::host_apartment::Window(hwnd);
        host.borrow().set_edit(
            super::preferences_layout::EditSlot::VaultDir,
            "relative\\bad",
        );
        assert_eq!(host.borrow().parse_draft().err(), Some(Page::Naming));
        host.borrow().set_edit(
            super::preferences_layout::EditSlot::VaultDir,
            r"D:\Obsidian\Assets",
        );
        let parsed = host.borrow().parse_draft().unwrap();
        assert_eq!(
            parsed.runtime_prefs.vault_export.directory,
            r"D:\Obsidian\Assets"
        );
    });
}
