//! Core state, hit targets, value formatters, and tray-adjacent placement for the fixed-size
//! (`860 × 580` DIP) Loom-aligned Preferences window.
use super::{preferences_shortcuts_catalog::Category, preferences_theme::px};
use crate::{
    app_settings_document::{BeautifySavedTemplate, LocalRuntimePrefs, RulerOptions},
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
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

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
    pub language: DisplayLanguage,
    pub autostart: Option<bool>,
    pub beautify_template: Option<BeautifySavedTemplate>,
}

impl Default for GeneralDraft {
    fn default() -> Self {
        Self {
            language: DisplayLanguage::SimplifiedChinese,
            autostart: None,
            beautify_template: None,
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::desktop) struct StorageClears {
    pub recycle: bool,
    pub favorites: bool,
    pub history: bool,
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
    pub storage_clears: StorageClears,
    pub restart_for_update: Option<std::sync::Arc<crate::app_updater::Staged>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum UpdateUi {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available(ReleaseInfo),
    Downloading(String),
    ReadyToRestart(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditSlot {
    WmPattern = 0,
    WmSize = 1,
    WmOpacity = 2,
    WmAngle = 3,
    WmStepX = 4,
    WmStepY = 5,
    NameSave = 6,
    NameDrag = 7,
    NameClip = 8,
    NameTitleLen = 9,
    NetAddress = 10,
}

impl EditSlot {
    pub(super) const COUNT: usize = 11;
    pub(super) const ALL: [Self; Self::COUNT] = [
        Self::WmPattern,
        Self::WmSize,
        Self::WmOpacity,
        Self::WmAngle,
        Self::WmStepX,
        Self::WmStepY,
        Self::NameSave,
        Self::NameDrag,
        Self::NameClip,
        Self::NameTitleLen,
        Self::NetAddress,
    ];

    pub(super) fn id(self) -> i32 {
        500 + self as i32
    }

    pub(super) fn from_id(id: i32) -> Option<Self> {
        let idx = (id - 500) as usize;
        Self::ALL.get(idx).copied()
    }

    pub(super) fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::WmSize
                | Self::WmOpacity
                | Self::WmAngle
                | Self::WmStepX
                | Self::WmStepY
                | Self::NameTitleLen
        )
    }

    pub(super) fn max_chars(self) -> usize {
        match self {
            Self::WmPattern | Self::NetAddress => 256,
            Self::WmSize | Self::WmOpacity | Self::NameTitleLen => 3,
            Self::WmAngle => 4,
            Self::WmStepX | Self::WmStepY => 7,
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
    FullscreenSelect,
    BeautifyConfig,
    BeautifyToggle,
    WmConfig,
    WmToggle,
    WmPosSelect,
    WmColorPick,
    ShortcutCat(usize),
    ShortcutPresetSelect,
    ShortcutReset,
    ShortcutCell(usize),
    DblClickSelect,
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

    pub(super) fn edit_of(&self, slot: EditSlot) -> Option<RECT> {
        self.edits.iter().find(|e| e.slot == slot).map(|e| e.box_rc)
    }

    pub(super) fn hit_test(&self, x: i32, y: i32) -> Option<Hit> {
        for &(hit, rc) in self.hits.iter().rev() {
            if x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom {
                return Some(hit);
            }
        }
        None
    }
}

pub(super) struct PrefsState {
    pub(super) initial: Draft,
    pub(super) draft: Draft,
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

pub(super) fn place_near_anchor(
    anchor: POINT,
    work: RECT,
    w: i32,
    h: i32,
    margin: i32,
) -> (i32, i32) {
    let min_x = work.left + margin;
    let max_x = (work.right - w - margin).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - h - margin).max(min_y);
    let mid_x = (work.left + work.right) / 2;
    let mid_y = (work.top + work.bottom) / 2;
    let raw_x = if anchor.x >= mid_x {
        anchor.x - w + 24
    } else {
        anchor.x - 24
    };
    let raw_y = if anchor.y >= mid_y {
        anchor.y - h - margin
    } else {
        anchor.y + margin
    };
    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

// Fit the fixed DIP layout to the actual target monitor, not a hidden tray owner.
pub(super) fn fit_dpi(dpi: u32, work: RECT, width: i32, height: i32) -> u32 {
    let fit = |size: i32, dip: i32| (size.max(0) as u64 * 96 / (dip + 24) as u64) as u32;
    dpi.min(fit(work.right - work.left, width))
        .min(fit(work.bottom - work.top, height))
        .max(48)
}

pub(super) unsafe fn initial_bounds(
    owner: HWND,
    anchor: Option<POINT>,
    width: i32,
    height: i32,
) -> (i32, i32, i32, i32, u32) {
    let mut rc = RECT::default();
    let centered = anchor.is_none()
        && !owner.0.is_null()
        && IsWindowVisible(owner).as_bool()
        && !IsIconic(owner).as_bool()
        && GetWindowRect(owner, &mut rc).is_ok();
    let mut pt = anchor.unwrap_or_default();
    let monitor = if centered {
        MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST)
    } else {
        if anchor.is_none() {
            let _ = GetCursorPos(&mut pt);
        }
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if GetMonitorInfoW(monitor, &mut mi).as_bool() {
        mi.rcWork
    } else {
        RECT {
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
            ..Default::default()
        }
    };
    let (mut dx, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    let dpi = fit_dpi(dx, work, width, height);
    let (w, h) = (px(dpi, width), px(dpi, height));
    let margin = px(dpi, 12)
        .min(((work.right - work.left - w) / 2).max(0))
        .min(((work.bottom - work.top - h) / 2).max(0));
    let (x, y) = if centered {
        let axis = |start: i32, end: i32, lower: i32, upper: i32, dim: i32| {
            ((start + end - dim) / 2)
                .clamp(lower + margin, (upper - dim - margin).max(lower + margin))
        };
        (
            axis(rc.left, rc.right, work.left, work.right, w),
            axis(rc.top, rc.bottom, work.top, work.bottom, h),
        )
    } else {
        place_near_anchor(pt, work, w, h, margin)
    };
    (x, y, w, h, dpi)
}

#[test]
fn preferences_scale_fits_short_work_area_and_keeps_full_dpi_when_possible() {
    for requested in [96, 120, 144, 192] {
        for (width, height) in [(1920, 1040), (3840, 2120), (1280, 680), (800, 480)] {
            let work = RECT {
                left: -width,
                top: 0,
                right: 0,
                bottom: height,
            };
            let dpi = fit_dpi(requested, work, WIN_W, WIN_H);
            assert!(px(dpi, WIN_W) <= width && px(dpi, WIN_H) <= height);
            if width == 3840 {
                assert_eq!(dpi, requested);
            }
        }
    }
}
