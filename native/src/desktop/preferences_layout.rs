//! Core state, hit targets, value formatters, and tray-adjacent placement for the fixed-size
//! (`860 × 580` DIP) Loom-aligned Preferences window.
#[cfg(test)]
pub(super) use super::preferences_placement::place_near_anchor;
pub(super) use super::preferences_placement::{fit_dpi, initial_bounds};
use super::preferences_shortcuts_catalog::Category;
use crate::{
    app_settings_document::{
        BeautifyPresets, BeautifySavedTemplate, LocalRuntimePrefs, RulerOptions,
    },
    app_updater::ReleaseInfo,
    cache_policy,
    desktop::export::watermark::Settings as WatermarkSettings,
    display_language::DisplayLanguage,
    file_naming_settings,
    session_library::recycle::policy,
    shortcut_policy,
};
use otter_core::pin_interaction_policy::PinInteractionPolicy;
use std::path::PathBuf;
use windows::Win32::Foundation::RECT;

pub(super) const WIN_W: i32 = 860;
pub(super) const WIN_H: i32 = 580;
pub(super) const HEADER_H: i32 = 48;
pub(super) const FOOTER_H: i32 = 52;
pub(super) const NAMING_CHIPS: [&str; 10] = [
    "{date}",
    "{time}",
    "{timestamp}",
    "{width}",
    "{height}",
    "{sourceApp}",
    "{windowTitle}",
    "{title}",
    "{app}",
    "{shortId}",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) enum Page {
    #[default]
    General,
    Shortcuts,
    Interactions,
    Naming,
    Cache,
    Recycle,
    Network,
    About,
}

impl Page {
    pub(super) const TABS: [Self; 7] = [
        Self::General,
        Self::Shortcuts,
        Self::Interactions,
        Self::Naming,
        Self::Cache,
        Self::Network,
        Self::About,
    ];

    pub(super) fn tab_index(self) -> usize {
        match self {
            Self::General => 0,
            Self::Shortcuts => 1,
            Self::Interactions => 2,
            Self::Naming => 3,
            Self::Cache | Self::Recycle => 4,
            Self::Network => 5,
            Self::About => 6,
        }
    }

    pub(super) fn tab_label_key(self) -> &'static str {
        match self {
            Self::General => "preferences-general",
            Self::Shortcuts => "preferences-shortcuts",
            Self::Interactions => "preferences-interactions",
            Self::Naming => "preferences-naming-short",
            Self::Cache | Self::Recycle => "preferences-cache-short",
            Self::Network => "preferences-network",
            Self::About => "preferences-about",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct GeneralDraft {
    pub theme: neuro_mini_ui::theme::Preference,
    pub language: DisplayLanguage,
    pub autostart: Option<bool>,
    pub beautify_template: Option<BeautifySavedTemplate>,
    pub beautify_presets: BeautifyPresets,
}

impl GeneralDraft {
    pub(in crate::desktop) fn appearance_changed(&self, other: &Self) -> bool {
        self.theme != other.theme
            || self.beautify_template != other.beautify_template
            || self.beautify_presets != other.beautify_presets
    }
}

impl Default for GeneralDraft {
    fn default() -> Self {
        Self {
            language: DisplayLanguage::SimplifiedChinese,
            theme: neuro_mini_ui::theme::Preference::Dark,
            autostart: None,
            beautify_template: None,
            beautify_presets: BeautifyPresets::default(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct InteractionsDraft {
    pub pin_interaction: PinInteractionPolicy,
    pub opacity_floor_locked: bool,
    pub rulers: RulerOptions,
}

impl Default for InteractionsDraft {
    fn default() -> Self {
        Self {
            pin_interaction: PinInteractionPolicy::default(),
            opacity_floor_locked: true,
            rulers: RulerOptions::default(),
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::desktop) struct StorageStats {
    pub profile_dir: Option<PathBuf>,
    pub temp_bytes: u64,
    pub temp_files: usize,
    pub recycle_count: usize,
    pub favorite_count: usize,
    pub history_count: usize,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct Draft {
    pub general: GeneralDraft,
    pub watermark: WatermarkSettings,
    pub interactions: InteractionsDraft,
    pub naming: file_naming_settings::Settings,
    pub cache: cache_policy::Policy,
    pub recycle: policy::Policy,
    pub shortcuts: shortcut_policy::Policy,
    pub runtime_prefs: LocalRuntimePrefs,
    pub storage_stats: StorageStats,
    pub restart_for_update: Option<std::sync::Arc<crate::app_updater::Staged>>,
}

impl Draft {
    /// A modal draft is a snapshot, not permission to overwrite unrelated live settings.
    pub(in crate::desktop) fn write_local_changes(
        &self,
        before: &Self,
        document: &mut crate::app_settings_document::Document,
    ) -> Result<(), String> {
        if self.shortcuts != before.shortcuts {
            document.set_local_shortcuts(self.shortcuts.clone())?;
        }
        if self.general.theme != before.general.theme {
            document.set_ui_theme(self.general.theme)?;
        }
        if self.runtime_prefs != before.runtime_prefs {
            document.set_local_runtime_prefs(self.runtime_prefs.clone())?;
        }
        if self.interactions.pin_interaction != before.interactions.pin_interaction {
            document.set_local_pin_interaction(self.interactions.pin_interaction)?;
        }
        if self.interactions.opacity_floor_locked != before.interactions.opacity_floor_locked {
            document.set_pin_opacity_floor_locked(self.interactions.opacity_floor_locked);
        }
        if self.interactions.rulers != before.interactions.rulers {
            document.set_ruler_options(self.interactions.rulers)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum UpdateUi {
    ManagedByLoom,
    NotConfigured,
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available(ReleaseInfo),
    Downloading(super::preferences_update::Download),
    ReadyToRestart(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditSlot {
    NameSave = 0,
    NameDrag = 1,
    NameClip = 2,
    NameTitleLen = 3,
    NetAddress = 4,
    VaultDir = 5,
    VaultTemplate = 6,
}

impl EditSlot {
    pub(super) const COUNT: usize = 7;
    pub(super) const ALL: [Self; Self::COUNT] = [
        Self::NameSave,
        Self::NameDrag,
        Self::NameClip,
        Self::NameTitleLen,
        Self::NetAddress,
        Self::VaultDir,
        Self::VaultTemplate,
    ];

    pub(super) fn id(self) -> i32 {
        500 + self as i32
    }

    pub(super) fn from_id(id: i32) -> Option<Self> {
        let idx = (id - 500) as usize;
        Self::ALL.get(idx).copied()
    }

    pub(super) fn is_numeric(self) -> bool {
        matches!(self, Self::NameTitleLen)
    }

    pub(super) fn max_chars(self) -> usize {
        match self {
            Self::NetAddress => 256,
            Self::NameTitleLen => 3,
            Self::VaultDir => 1024,
            Self::VaultTemplate => 512,
            Self::NameSave | Self::NameDrag | Self::NameClip => 4096,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Tab(usize),
    Close,
    Cancel,
    Apply,
    LangSelect,
    AutostartToggle,
    CloseToTrayToggle,
    Fullscreen(usize),
    BeautifyConfig,
    BeautifyToggle,
    WmConfig,
    WmToggle,
    ShortcutCat(usize),
    ShortcutPresetSelect,
    ShortcutReset,
    ShortcutCell(usize),
    DblClickSelect,
    EdgeHideToggle,
    EdgeHideLeft,
    EdgeHideRight,
    EdgeHideTop,
    EdgeHideBottom,
    WinCapModeClean,
    WinCapModeLegacy,
    WinCapShadowToggle,
    HideDesktopIconsToggle,
    AutoCopyOcrSelection,
    RedactStyleAutoFill,
    RedactStyleMosaic,
    RedactStyleSolid,
    QaAfterPin,
    QaAfterQuickAccess,
    QaMaxCountSelect,
    QaCornerSelect,
    QaHoverExpand,
    QaMirrorCaptures,
    QaCollectClipboard,
    QaAutoFoldSelect,
    AiEdgeOriginal,
    AiEdgeOptimal1568,
    AiEdgeCompact1092,
    AiTrimMarginsToggle,
    VaultBrowse,
    VaultPresetObsidian,
    VaultPresetMarkdown,
    VaultFmtPng,
    VaultFmtWebp,
    RedactToggle,
    OpacityLockToggle,
    RulerKindSelect,
    RulerVisSelect,
    RulerSingleToggle,
    NamingPresetSelect,
    NamingReset,
    NamingChip(usize),
    CacheLimitSelect,
    CacheDaysSelect,
    CacheClear,
    RecycleLimitSelect,
    RecycleDaysSelect,
    RecycleClear,
    FavClear,
    HistoryClear,
    NetModeSelect,
    NetProtoSelect,
    AboutCheckUpdate,
    AboutRetryUpdate,
    AboutApplyUpdate,
    AboutAutoUpdateToggle,
    AboutLogSelect,
    AboutOpenDir,
    AboutGithub,
    Scrollbar,
}

#[derive(Clone, Copy)]
pub(super) struct EditPlacement {
    pub(super) slot: EditSlot,
    pub(super) box_rc: RECT,
    pub(super) edit_rc: RECT,
    pub(super) visible: bool,
}

#[derive(Clone, Copy)]
pub(super) enum ShortcutRow {
    Header(&'static str),
    Pair(usize, Option<usize>),
}

pub(super) struct Layout {
    pub(super) dpi: u32,
    pub(super) header: RECT,
    pub(super) footer: RECT,
    pub(super) sheet: RECT,
    pub(super) grid_viewport: RECT,
    pub(super) hits: Vec<(Hit, RECT)>,
    pub(super) edits: Vec<EditPlacement>,
    pub(super) rows: Vec<RECT>,
    pub(super) cards: Vec<RECT>,
    pub(super) shortcut_rows: Vec<ShortcutRow>,
    pub(super) scroll_thumb: Option<(RECT, i32, i32)>,
}

impl Layout {
    pub(super) fn rect_of(&self, target: Hit) -> Option<RECT> {
        self.hits
            .iter()
            .find(|(h, _)| *h == target)
            .map(|(_, r)| *r)
    }

    pub(super) fn hit_test(&self, x: i32, y: i32) -> Option<Hit> {
        self.hit_at(x, y).map(|(hit, _)| hit)
    }

    // The visible intersection is also the popup anchor. Keep the header and
    // footer independent of the scrolling cards beneath them.
    pub(super) fn hit_at(&self, x: i32, y: i32) -> Option<(Hit, RECT)> {
        for &(hit, mut rc) in self.hits.iter().rev() {
            if x < rc.left || x >= rc.right || y < rc.top || y >= rc.bottom {
                continue;
            }
            if !self.cards.is_empty()
                && !matches!(hit, Hit::Tab(_) | Hit::Close | Hit::Apply | Hit::Cancel)
            {
                rc.top = rc.top.max(self.sheet.top);
                rc.bottom = rc.bottom.min(self.sheet.bottom);
                if y < rc.top || y >= rc.bottom {
                    continue;
                }
            }
            return Some((hit, rc));
        }
        None
    }
}

pub(super) struct PrefsState {
    pub(super) initial: Draft,
    pub(super) draft: Draft,
    pub(super) storage: super::preferences_storage::State,
    pub(super) page: Page,
    pub(super) shortcut_cat: Category,
    pub(super) shortcut_preset_idx: usize,
    pub(super) custom_shortcuts: shortcut_policy::Policy,
    pub(super) naming_preset_idx: usize,
    pub(super) custom_naming: file_naming_settings::Settings,
    pub(super) armed_slot: Option<usize>,
    pub(super) hover: Option<Hit>,
    pub(super) open_select: Option<Hit>,
    pub(super) focused_edit: Option<EditSlot>,
    pub(super) active_naming: EditSlot,
    pub(super) status: String,
    pub(super) status_is_error: bool,
    pub(super) scroll: i32,
    pub(super) thumb_drag: Option<(i32, i32)>,
    pub(super) naming_preview: String,
    pub(super) update: UpdateUi,
    pub(super) auto_checked: bool,
    pub(super) result: Option<Draft>,
    pub(super) done: bool,
}

impl PrefsState {
    // Library cleanup can postpone dispatch of Apply. A later Cancel during that
    // wait discards the queued draft, never the independent storage action.
    pub(super) fn cancel(&mut self) {
        self.result = None;
        self.done = true;
    }

    pub(super) fn new(page: Page, initial: Draft) -> Self {
        let shortcut_preset_idx =
            super::preferences_selects::detect_shortcut_preset(&initial.shortcuts);
        let custom_shortcuts = if shortcut_preset_idx == 0 {
            initial.shortcuts.clone()
        } else {
            crate::shortcut_presets::Preset::Otter.policy(initial.shortcuts.fullscreen)
        };
        let naming_preset_idx = super::preferences_selects::detect_naming_preset(&initial.naming);
        let custom_naming = if naming_preset_idx == 0 {
            initial.naming.clone()
        } else {
            file_naming_settings::Settings::default()
        };
        Self {
            draft: initial.clone(),
            storage: Default::default(),
            initial,
            page,
            shortcut_cat: Category::All,
            shortcut_preset_idx,
            custom_shortcuts,
            naming_preset_idx,
            custom_naming,
            armed_slot: None,
            hover: None,
            open_select: None,
            focused_edit: None,
            active_naming: EditSlot::NameSave,
            status: String::new(),
            status_is_error: false,
            scroll: 0,
            thumb_drag: None,
            naming_preview: String::new(),
            update: UpdateUi::Idle,
            auto_checked: false,
            result: None,
            done: false,
        }
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 10.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
