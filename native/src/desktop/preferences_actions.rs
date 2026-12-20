//! Non-dropdown actions for Preferences: color picker, temp cache cleanup, Shell directory/URL
//! openers, shortcut presets/reset/recording with OS occupancy checks, and live naming preview.
use super::{
    preferences_layout::{format_bytes, Page, PrefsState, UpdateUi},
    preferences_shortcuts_catalog::{action_label, CATALOG},
};
use crate::{
    app_settings_document::{ProxyMode, ProxySettings},
    app_updater::{self, CheckOutcome, ReleaseInfo},
    desktop::color_dialog,
    file_naming,
    shortcut_policy::{Chord, ALT, CTRL, GLOBAL, SHIFT},
    shortcut_presets::Preset,
    stroke_style::Color,
    ui_text::{format, format1, text},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        UI::{
            Input::KeyboardAndMouse::*,
            Shell::ShellExecuteW,
            WindowsAndMessaging::{KillTimer, SetTimer, SW_SHOWNORMAL},
        },
    },
};

const PROBE_ID: i32 = 0x7E4D;
const REPO_URL: &str = "https://github.com/aiaimimi0920/Otter";
pub(super) const UPDATE_TIMER: usize = 0x530;

pub(super) enum UpdateEvent {
    Checked(Result<CheckOutcome, String>),
    InstallFinished(Result<app_updater::Staged, String>),
}

pub(super) unsafe fn pick_watermark_color(hwnd: HWND, state: &mut PrefsState) {
    let rgb = state.draft.watermark.rgb;
    let cur = Color(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    );
    if let Some(Color(r, g, b)) = color_dialog::choose(hwnd, cur) {
        state.draft.watermark.rgb = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    }
}

pub(super) const CACHE_TIMER: usize = 0x531;

struct CacheReport {
    removed: usize,
    freed: u64,
    remaining: (u64, usize),
}

pub(super) struct CacheCleanup {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<std::io::Result<CacheReport>>,
}

impl CacheCleanup {
    fn start(dir: std::path::PathBuf) -> std::io::Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&cancel);
        let (tx, result) = mpsc::channel();
        // Lock acquisition and ownership hashes (including large animated originals) stay off the UI thread.
        std::thread::Builder::new()
            .name("otter-cache-clear".into())
            .spawn(move || {
                let report = crate::clipboard_cache::clear_unlocked(&dir, &signal).map(
                    |(removed, freed)| CacheReport {
                        removed,
                        freed,
                        remaining: crate::clipboard_cache::inspect_usage(&dir),
                    },
                );
                let _ = tx.send(report);
            })?;
        Ok(Self { cancel, result })
    }
}

impl Drop for CacheCleanup {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl super::preferences_window::WindowHost {
    pub(super) unsafe fn clear_temp_cache(&mut self, hwnd: HWND) {
        let Some(dir) = self.state.draft.storage_stats.profile_dir.clone() else {
            return;
        };
        if self.cleanup.is_some() || self.state.done {
            return;
        }
        self.state.status.clear();
        let job = if SetTimer(Some(hwnd), CACHE_TIMER, 75, None) == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            CacheCleanup::start(dir)
        };
        match job {
            Ok(job) => self.cleanup = Some(job),
            Err(error) => {
                let _ = KillTimer(Some(hwnd), CACHE_TIMER);
                self.state.status_is_error = true;
                self.state.status = error.to_string();
            }
        }
    }

    pub(super) unsafe fn poll_cache_cleanup(&mut self, hwnd: HWND) {
        let Some(job) = &self.cleanup else { return };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(std::io::Error::other("Cache cleanup worker stopped")),
        };
        self.cleanup = None;
        let _ = KillTimer(Some(hwnd), CACHE_TIMER);
        let state = &mut self.state;
        if let Ok(report) = &result {
            let stats = &mut state.draft.storage_stats;
            (stats.temp_bytes, stats.temp_files) = report.remaining;
        }
        if !matches!(state.page, Page::Cache | Page::Recycle) || !state.status.is_empty() {
            return;
        }
        state.status_is_error = result.is_err();
        state.status = match result {
            Ok(report) if report.removed == 0 => text("preferences-storage-temp-empty").into(),
            Ok(report) => format(
                "preferences-storage-temp-cleared",
                &[
                    ("count", report.removed.to_string().into()),
                    ("size", format_bytes(report.freed).into()),
                ],
            ),
            Err(error) => error.to_string(),
        };
    }
}

#[test]
fn preferences_cache_worker_cancels_behind_a_held_lock_on_window_teardown() {
    use std::os::windows::fs::OpenOptionsExt;
    struct CacheDir(std::path::PathBuf);
    impl Drop for CacheDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0.join("cache.lock"));
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    let root = crate::capture_history::store::fixture::Root::new();
    let dir = root.path().join("clipboard_cache");
    std::fs::create_dir(&dir).unwrap();
    let _cache = CacheDir(dir.clone());
    let _lock = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(dir.join("cache.lock"))
        .unwrap();
    let mut job = CacheCleanup::start(root.path().to_owned()).unwrap();
    let rx = std::mem::replace(&mut job.result, mpsc::channel().1);
    drop(job);
    let result = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(matches!(result, Err(e) if e.kind() == std::io::ErrorKind::Interrupted));
}

pub(super) unsafe fn open_profile_dir(hwnd: HWND, state: &PrefsState) {
    if let Some(dir) = &state.draft.storage_stats.profile_dir {
        let _ = std::fs::create_dir_all(dir);
        let _ = ShellExecuteW(
            Some(hwnd),
            w!("open"),
            &HSTRING::from(dir.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

pub(super) unsafe fn open_github(hwnd: HWND) {
    let _ = ShellExecuteW(
        Some(hwnd),
        w!("open"),
        &HSTRING::from(REPO_URL),
        None,
        None,
        SW_SHOWNORMAL,
    );
}

/// Select a shortcut preset from the dropdown (`0 = Custom`, `1 = Otter`, `2 = Snipaste`, `3 = WeChat`).
pub(super) fn select_shortcut_preset(state: &mut PrefsState, idx: usize) {
    state.armed_slot = None;
    let fs = state.draft.shortcuts.fullscreen;
    if idx == 0 {
        state.draft.shortcuts.bindings = state.custom_shortcuts.bindings.clone();
        state.draft.shortcuts.fullscreen = fs;
        state.shortcut_preset_idx = 0;
    } else if let Some(&preset) = Preset::ALL.get(idx - 1) {
        state.draft.shortcuts = preset.policy(fs);
        state.shortcut_preset_idx = idx;
    }
    state.status.clear();
}

/// Restore every shortcut binding (global & tool) to the last saved configuration (`initial`).
pub(super) fn reset_shortcuts(state: &mut PrefsState) {
    state.armed_slot = None;
    let fs = state.draft.shortcuts.fullscreen;
    state.draft.shortcuts = state.initial.shortcuts.clone();
    state.draft.shortcuts.fullscreen = fs;
    state.shortcut_preset_idx =
        super::preferences_selects::detect_shortcut_preset(&state.draft.shortcuts);
    if state.shortcut_preset_idx == 0 {
        state.custom_shortcuts = state.draft.shortcuts.clone();
    }
    state.status.clear();
}

impl super::preferences_window::WindowHost {
    pub(super) unsafe fn proxy(&self) -> ProxySettings {
        let mut proxy = self.state.draft.runtime_prefs.proxy.clone();
        if proxy.mode == ProxyMode::Custom {
            proxy.address = self.read_edit(super::preferences_layout::EditSlot::NetAddress);
        }
        proxy
    }

    pub(super) unsafe fn start_update(&mut self, hwnd: HWND, install: Option<ReleaseInfo>) {
        if self.updates.is_some() || self.state.done {
            return;
        }
        let proxy = self.proxy();
        if let Err(error) = proxy.validate() {
            self.state.update = UpdateUi::Failed(error);
            return;
        }
        self.state.auto_checked = true;
        self.state.update = install.as_ref().map_or(UpdateUi::Checking, |info| {
            UpdateUi::Downloading(info.version.clone())
        });
        let (tx, rx) = mpsc::channel();
        let alive = Arc::clone(&self.alive);
        if SetTimer(Some(hwnd), UPDATE_TIMER, 75, None) == 0 {
            self.state.update = UpdateUi::Failed("Update timer unavailable".into());
            return;
        }
        let worker = std::thread::Builder::new()
            .name("otter-update".into())
            .spawn(move || {
                let event = match install {
                    Some(info) => UpdateEvent::InstallFinished(
                        app_updater::download_and_stage_update(&info, &proxy, &alive),
                    ),
                    None => UpdateEvent::Checked(app_updater::check_latest(
                        env!("CARGO_PKG_VERSION"),
                        &proxy,
                        &alive,
                    )),
                };
                let _ = tx.send(event);
            });
        match worker {
            Ok(_) => self.updates = Some(rx),
            Err(err) => {
                let _ = KillTimer(Some(hwnd), UPDATE_TIMER);
                self.state.update = UpdateUi::Failed(err.to_string());
            }
        }
    }

    pub(super) unsafe fn poll_update(&mut self, hwnd: HWND) {
        if self.state.done {
            return;
        }
        let Some(rx) = &self.updates else { return };
        let event = match rx.try_recv() {
            Ok(event) => event,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => UpdateEvent::Checked(Err("Update worker stopped".into())),
        };
        self.updates = None;
        let _ = KillTimer(Some(hwnd), UPDATE_TIMER);
        self.state.update = match event {
            UpdateEvent::Checked(Ok(CheckOutcome::UpToDate { latest, .. })) => {
                UpdateUi::UpToDate(latest)
            }
            UpdateEvent::Checked(Ok(CheckOutcome::Available(info))) => UpdateUi::Available(info),
            UpdateEvent::Checked(Err(err)) | UpdateEvent::InstallFinished(Err(err)) => {
                UpdateUi::Failed(err)
            }
            UpdateEvent::InstallFinished(Ok(stage)) => {
                let UpdateUi::Downloading(version) = &self.state.update else {
                    return;
                };
                // Updating is not an implicit click on Apply (especially not on Clear History).
                let mut result = self.state.initial.clone();
                result.restart_for_update = Some(Arc::new(stage));
                self.state.result = Some(result);
                self.state.done = true;
                UpdateUi::ReadyToRestart(version.clone())
            }
        };
    }
}

pub(super) unsafe fn record_shortcut_key(
    hwnd: HWND,
    state: &mut PrefsState,
    vk: u32,
    modifiers: u8,
    win_down: bool,
) -> bool {
    let Some(slot) = state.armed_slot else {
        return false;
    };
    if slot >= CATALOG.len() {
        state.armed_slot = None;
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 {
        state.armed_slot = None;
        state.status.clear();
        return true;
    }
    let Some((action, is_global)) = CATALOG[slot].policy_action() else {
        state.armed_slot = None;
        return true;
    };
    if vk == VK_BACK.0 as u32 || vk == VK_DELETE.0 as u32 {
        state.draft.shortcuts.set_chord(action, None);
        state.custom_shortcuts.bindings = state.draft.shortcuts.bindings.clone();
        state.shortcut_preset_idx = 0;
        state.armed_slot = None;
        state.status.clear();
        return true;
    }
    let invalid = || {
        text(if is_global {
            "preferences-shortcut-invalid"
        } else {
            "preferences-shortcut-tool-invalid"
        })
        .to_owned()
    };
    let Ok(key) = u8::try_from(vk) else {
        state.status_is_error = true;
        state.status = invalid();
        return true;
    };
    let chord = Chord { key, modifiers };
    if win_down || !chord.is_valid(is_global) {
        state.status_is_error = true;
        state.status = invalid();
        return true;
    }
    if let Some(other) = state.draft.shortcuts.conflict_for(action, chord) {
        state.status_is_error = true;
        state.status = format1(
            "preferences-shortcut-conflict",
            "action",
            action_label(other),
        );
        return true;
    }
    let held = GLOBAL
        .iter()
        .any(|(id, _)| state.initial.shortcuts.chord(id) == Some(chord));
    if is_global && !held && !probe_os_available(hwnd, chord) {
        state.status_is_error = true;
        state.status = text("preferences-shortcut-occupied").into();
        return true;
    }
    state.draft.shortcuts.set_chord(action, Some(chord));
    state.custom_shortcuts.bindings = state.draft.shortcuts.bindings.clone();
    state.shortcut_preset_idx = 0;
    state.armed_slot = None;
    state.status.clear();
    true
}

pub(super) fn render_naming_preview(pattern: &str, max_len: &str) -> String {
    max_len
        .trim()
        .parse()
        .ok()
        .and_then(|limit| {
            file_naming::render(
                pattern,
                &file_naming::Context {
                    app: "Otter",
                    kind: "png",
                    label: "Pin",
                    title: "Screenshot",
                    process: "chrome",
                    source_app: "Chrome",
                    window_title: "Design Spec",
                    unit_id: "unit-001",
                    short_id: "a1b2c3",
                    width: Some(1920),
                    height: Some(1080),
                },
                &file_naming::Moment {
                    date: "2026-12-04",
                    time: "145230",
                    timestamp: "20261204_145230",
                },
                limit,
            )
            .ok()
        })
        .map(|stem| format!("{stem}.png"))
        .unwrap_or_else(|| "—".into())
}

unsafe fn probe_os_available(hwnd: HWND, chord: Chord) -> bool {
    let mut mods = HOT_KEY_MODIFIERS(MOD_NOREPEAT.0);
    if chord.modifiers & ALT != 0 {
        mods |= MOD_ALT;
    }
    if chord.modifiers & CTRL != 0 {
        mods |= MOD_CONTROL;
    }
    if chord.modifiers & SHIFT != 0 {
        mods |= MOD_SHIFT;
    }
    if RegisterHotKey(Some(hwnd), PROBE_ID, mods, u32::from(chord.key)).is_ok() {
        let _ = UnregisterHotKey(Some(hwnd), PROBE_ID);
        true
    } else {
        false
    }
}
