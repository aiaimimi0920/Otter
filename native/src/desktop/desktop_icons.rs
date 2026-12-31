//! One-click and temporary capture-time hiding of Windows desktop icons.
//!
//! Targets Explorer's icon child (`SysListView32`) directly via `ShowWindowAsync(list, SW_HIDE /
//! SW_SHOW)` while leaving its parent `SHELLDLL_DefView` (`alpha=255`) and wallpaper layer
//! untouched. This preserves Win11/Win10 wallpaper transparency without gray backgrounds AND avoids
//! `WM_COMMAND 0x7402`'s Registry write, system-wide `WM_SETTINGCHANGE` broadcast, and Explorer
//! shell reload—enabling instant post-capture restoration right before the new pin opens with zero
//! drag stutter. Falls back to `WM_COMMAND 0x7402` + pointer-idle-gated restore only if direct
//! `SysListView32` hiding does not take effect.
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::RefCell,
    fs::OpenOptions,
    io::Write,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use windows::core::w;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};

const FLAG_FILE: &str = "desktop-icons-hidden.flag";
const TOGGLE_DESKTOP_ICONS_CMD: usize = 0x7402;
const LIST_HIDE_WAIT_STEPS: usize = 20;
const LIST_HIDE_WAIT_MS: u64 = 3;
const HIDE_TIMEOUT_MS: u32 = 250;
const ASYNC_RESTORE_POLL_MS: u64 = 30;
const ASYNC_RESTORE_MIN_DELAY: Duration = Duration::from_millis(360);
const ASYNC_RESTORE_QUIET_WINDOW: Duration = Duration::from_millis(260);
const ASYNC_RESTORE_MAX_MOVING: Duration = Duration::from_millis(3500);
const ASYNC_RESTORE_MAX_DRAG: Duration = Duration::from_millis(8000);
const POINTER_STILL_PX: i32 = 3;

#[path = "desktop_icons_retry.rs"]
mod retry;
use retry::{schedule_async_restore, take_pending};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HideMethod {
    /// Direct `SysListView32` `ShowWindowAsync(SW_HIDE/SW_SHOW)`: preserves `SHELLDLL_DefView`
    /// wallpaper transparency, skips Registry & `WM_SETTINGCHANGE`, restores immediately.
    ListViewWindow,
    /// Fallback `WM_COMMAND 0x7402` with pointer-idle-gated off-UI-thread restore.
    ExplorerCommand,
}

/// Defers fallback `WM_COMMAND 0x7402` restore until active pin dragging and rapid cursor motion
/// settle so Explorer's `WM_SETTINGCHANGE` broadcast and desktop icon repaint never hitch frames.
struct RestoreGate {
    started: Instant,
    last_pt: (i32, i32),
    still_since: Instant,
    released_at: Instant,
}

impl RestoreGate {
    fn new(now: Instant, pt: (i32, i32)) -> Self {
        Self {
            started: now,
            last_pt: pt,
            still_since: now,
            released_at: now,
        }
    }

    fn ready(&mut self, now: Instant, pt: (i32, i32), button_down: bool) -> bool {
        let moved = (pt.0 - self.last_pt.0).abs() > POINTER_STILL_PX
            || (pt.1 - self.last_pt.1).abs() > POINTER_STILL_PX;
        if button_down {
            self.released_at = now;
        }
        if button_down || moved {
            self.last_pt = pt;
            self.still_since = now;
        }
        let elapsed = now.saturating_duration_since(self.started);
        if elapsed >= ASYNC_RESTORE_MAX_DRAG {
            return true;
        }
        if button_down {
            return false;
        }
        if now.saturating_duration_since(self.released_at) >= ASYNC_RESTORE_MAX_MOVING {
            return true;
        }
        elapsed >= ASYNC_RESTORE_MIN_DELAY
            && now.saturating_duration_since(self.still_since) >= ASYNC_RESTORE_QUIET_WINDOW
    }
}

unsafe fn sample_pointer() -> ((i32, i32), bool) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
        || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0
        || GetAsyncKeyState(VK_MBUTTON.0 as i32) < 0;
    ((pt.x, pt.y), down)
}

#[derive(Default)]
struct IconState {
    manual_method: Option<HideMethod>,
    temp_depth: u32,
    temp_method: Option<HideMethod>,
    profile_dir: Option<PathBuf>,
}

thread_local! {
    static ICONS: RefCell<IconState> = RefCell::new(IconState::default());
}

/// Locate Explorer's `(SHELLDLL_DefView, SysListView32)` handles under `Progman` or top-level
/// `WorkerW`. Never caches raw HWNDs across calls because Explorer restarts invalidate handles.
unsafe fn find_desktop_views() -> Option<(HWND, HWND)> {
    let find_under = |parent: HWND| -> Option<(HWND, HWND)> {
        if parent.0.is_null() {
            return None;
        }
        let view = FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None).ok()?;
        if view.0.is_null() {
            return None;
        }
        let list = FindWindowExW(Some(view), None, w!("SysListView32"), None).ok()?;
        (!list.0.is_null()).then_some((view, list))
    };
    let shell = GetShellWindow();
    if let Some(pair) = find_under(shell) {
        return Some(pair);
    }
    if let Ok(progman) = FindWindowW(w!("Progman"), None) {
        if let Some(pair) = find_under(progman) {
            return Some(pair);
        }
    }
    let mut after: Option<HWND> = None;
    for _ in 0..256 {
        let Ok(worker) = FindWindowExW(None, after, w!("WorkerW"), None) else {
            break;
        };
        if worker.0.is_null() {
            break;
        }
        if let Some(pair) = find_under(worker) {
            return Some(pair);
        }
        after = Some(worker);
    }
    None
}

unsafe fn hide_list_view_direct(list: HWND, flush_dwm: bool) -> Option<bool> {
    if !ShowWindowAsync(list, SW_HIDE).as_bool() {
        return None;
    }
    for _ in 0..LIST_HIDE_WAIT_STEPS {
        if !IsWindowVisible(list).as_bool() {
            if flush_dwm {
                let _ = DwmFlush();
            }
            return Some(true);
        }
        std::thread::sleep(Duration::from_millis(LIST_HIDE_WAIT_MS));
    }
    if !IsWindowVisible(list).as_bool() {
        if flush_dwm {
            let _ = DwmFlush();
        }
        Some(true)
    } else {
        Some(false)
    }
}

unsafe fn restore_icons(profile: Option<&Path>, method: HideMethod) -> bool {
    let Some((view, list)) = find_desktop_views() else {
        return false;
    };
    if !IsWindowVisible(list).as_bool() {
        match method {
            HideMethod::ListViewWindow => {
                let _ = ShowWindowAsync(list, SW_SHOW);
            }
            HideMethod::ExplorerCommand => toggle_explorer_icons_sync(view, false),
        }
    }
    for _ in 0..LIST_HIDE_WAIT_STEPS * 3 {
        if IsWindowVisible(list).as_bool() {
            remove_flag(profile);
            return true;
        }
        std::thread::sleep(Duration::from_millis(LIST_HIDE_WAIT_MS));
    }
    if IsWindowVisible(list).as_bool() {
        remove_flag(profile);
        return true;
    }
    false
}

unsafe fn toggle_explorer_icons_sync(def_view: HWND, flush_dwm: bool) {
    let mut _res = 0usize;
    let _ = SendMessageTimeoutW(
        def_view,
        WM_COMMAND,
        WPARAM(TOGGLE_DESKTOP_ICONS_CMD),
        LPARAM(0),
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        HIDE_TIMEOUT_MS,
        Some(&mut _res),
    );
    if flush_dwm {
        let _ = DwmFlush();
    }
}

unsafe fn hide_desktop(
    view: HWND,
    list: HWND,
    flush_dwm: bool,
    profile: Option<&Path>,
) -> Option<HideMethod> {
    if !IsWindowVisible(list).as_bool() {
        return None;
    }
    let mut flag = write_flag(profile)?;
    let hidden = hide_list_view_direct(list, flush_dwm);
    if !IsWindow(Some(list)).as_bool() {
        discard_marker(&flag);
        return None;
    }
    if hidden == Some(true) || !IsWindowVisible(list).as_bool() {
        return Some(HideMethod::ListViewWindow);
    }
    // A queued hide may still run. Do not race it with a non-idempotent Explorer toggle.
    if hidden == Some(false) {
        cancel_hide(&flag, || ShowWindowAsync(list, SW_SHOW).as_bool());
        return None;
    }
    if flag.write_all(b"explorer\n").is_err() {
        let _ = ShowWindowAsync(list, SW_SHOW);
        discard_marker(&flag);
        return None;
    }
    toggle_explorer_icons_sync(view, flush_dwm);
    if IsWindowVisible(list).as_bool() {
        cancel_hide(&flag, || ShowWindowAsync(list, SW_SHOW).as_bool());
        return None;
    }
    Some(HideMethod::ExplorerCommand)
}

fn cancel_hide(flag: &std::fs::File, show: impl FnOnce() -> bool) {
    if show() {
        discard_marker(flag);
    }
}

fn read_flag(profile_dir: Option<&Path>) -> Option<HideMethod> {
    let dir = profile_dir?;
    let _pins = crate::profile_directory::pin_existing(dir).ok()?;
    let bytes =
        super::session_job::file::read_limited(&dir.join(FLAG_FILE), &AtomicBool::new(false), 32)
            .ok()?;
    match bytes.as_slice() {
        b"hidden=1\n" => Some(HideMethod::ListViewWindow),
        b"hidden=1\nexplorer\n" => Some(HideMethod::ExplorerCommand),
        _ => None,
    }
}

fn discard_marker(marker: &std::fs::File) {
    if let Err(err) = crate::session_file_rename::retire(marker) {
        eprintln!("native-desktop-icons-marker: {err}");
    }
}

fn write_flag(profile_dir: Option<&Path>) -> Option<std::fs::File> {
    let dir = profile_dir?;
    let _pins = crate::profile_directory::pin(dir).ok()?;
    let path = dir.join(FLAG_FILE);
    // Called only for a visible list with no outstanding restore owner. Never
    // truncate an unrecognized marker, a reparse target or another writer's file.
    remove_flag(profile_dir);
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(GENERIC_WRITE.0 | windows::Win32::Storage::FileSystem::DELETE.0)
        .share_mode(0)
        .open(&path)
        .ok()?;
    if f.write_all(b"hidden=1\n").is_err() {
        discard_marker(&f);
        return None;
    }
    Some(f)
}

fn remove_flag(profile_dir: Option<&Path>) {
    let Some(dir) = profile_dir else { return };
    let Ok(_pins) = crate::profile_directory::pin_existing(dir) else {
        return;
    };
    if read_flag(profile_dir).is_some() {
        if let Err(error) = std::fs::remove_file(dir.join(FLAG_FILE)) {
            eprintln!("native-desktop-icons-marker: {error}");
        }
    }
}

pub(super) fn set_profile_dir(dir: Option<PathBuf>) {
    ICONS.with(|cell| cell.borrow_mut().profile_dir = dir);
}

pub(super) fn is_manually_hidden() -> bool {
    ICONS.with(|cell| cell.borrow().manual_method.is_some())
}

/// Crash recovery on startup: restore `SHELLDLL_DefView` visibility/alpha (if left altered by an
/// earlier build) and `SysListView32` icon visibility, then clear the recovery flag.
pub(super) unsafe fn recover_if_needed(profile_dir: Option<&Path>) {
    set_profile_dir(profile_dir.map(Path::to_path_buf));
    let Some(method) = read_flag(profile_dir) else {
        return;
    };
    if let Some((view, _)) = find_desktop_views() {
        if !IsWindowVisible(view).as_bool() {
            let _ = ShowWindowAsync(view, SW_SHOW);
        }
        let ex = GetWindowLongW(view, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_LAYERED.0) != 0 {
            let mut alpha = 255u8;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            if GetLayeredWindowAttributes(view, None, Some(&mut alpha), Some(&mut flags)).is_ok()
                && (flags.0 & LWA_ALPHA.0) != 0
                && (flags.0 & LWA_COLORKEY.0) == 0
                && alpha < 255
            {
                let _ = SetLayeredWindowAttributes(view, COLORREF(0), 255, LWA_ALPHA);
            }
        }
    }
    if !restore_icons(profile_dir, method) {
        schedule_async_restore(profile_dir.map(Path::to_path_buf), method);
    }
}

/// Manual tray menu toggle: hide icons if currently visible, or restore if manually hidden by Otter.
pub(super) unsafe fn toggle_manual() {
    let (current, profile) = ICONS.with(|cell| {
        let s = cell.borrow();
        (s.manual_method, s.profile_dir.clone())
    });
    let Some((view, list)) = find_desktop_views() else {
        return;
    };
    let had_pending = take_pending();
    match current {
        None => {
            if !IsWindowVisible(list).as_bool() {
                if let Some(method) = had_pending {
                    ICONS.with(|cell| cell.borrow_mut().manual_method = Some(method));
                } else {
                    ICONS.with(|cell| {
                        let mut s = cell.borrow_mut();
                        s.manual_method = s.temp_method.take();
                    });
                }
                return;
            }
            if let Some(method) = hide_desktop(view, list, false, profile.as_deref()) {
                ICONS.with(|cell| cell.borrow_mut().manual_method = Some(method));
            }
        }
        Some(method) => {
            let transferred = ICONS.with(|cell| {
                let mut s = cell.borrow_mut();
                if s.temp_depth == 0 {
                    return false;
                }
                s.temp_method = s.manual_method.take();
                true
            });
            if !transferred && restore_icons(profile.as_deref(), method) {
                ICONS.with(|cell| cell.borrow_mut().manual_method = None);
            }
        }
    }
}

/// Ensure desktop icons hidden by Otter are restored cleanly before normal exit.
pub(super) unsafe fn restore_on_shutdown() {
    let had_pending = take_pending();
    let (manual, temp, profile) = ICONS.with(|cell| {
        let mut s = cell.borrow_mut();
        s.temp_depth = 0;
        (
            s.manual_method.take(),
            s.temp_method.take(),
            s.profile_dir.clone(),
        )
    });
    if let Some(method) = manual.or(temp).or(had_pending) {
        restore_icons(profile.as_deref(), method);
    }
}

/// RAII scope guard that temporarily hides desktop icons while capturing or recording,
/// restoring `SysListView32` immediately once pixel acquisition ends.
pub(super) struct TempHideGuard {
    active: bool,
}

impl TempHideGuard {
    pub(super) unsafe fn enter(enabled: bool) -> Self {
        if !enabled {
            return Self { active: false };
        }
        let (first_layer, already_manual, profile) = ICONS.with(|cell| {
            let mut s = cell.borrow_mut();
            s.temp_depth = s.temp_depth.saturating_add(1);
            (
                s.temp_depth == 1,
                s.manual_method.is_some(),
                s.profile_dir.clone(),
            )
        });
        if first_layer && !already_manual {
            let pending = take_pending();
            let method = match find_desktop_views() {
                Some((view, list)) if IsWindowVisible(list).as_bool() => {
                    hide_desktop(view, list, true, profile.as_deref())
                }
                _ => pending,
            };
            ICONS.with(|cell| cell.borrow_mut().temp_method = method);
        }
        Self { active: true }
    }
}

impl TempHideGuard {
    fn release(
        &mut self,
        show: impl FnOnce(Option<&Path>, HideMethod) -> bool,
        retry: impl FnOnce(Option<PathBuf>, HideMethod),
    ) {
        if !std::mem::take(&mut self.active) {
            return;
        }
        let (method, profile) = ICONS.with(|cell| {
            let mut s = cell.borrow_mut();
            s.temp_depth = s.temp_depth.saturating_sub(1);
            if s.temp_depth > 0 {
                return (None, None);
            }
            let method = s.temp_method.take();
            if s.manual_method.is_some() {
                return (None, None);
            }
            (method, s.profile_dir.clone())
        });
        if let Some(method) = method {
            if method == HideMethod::ExplorerCommand || !show(profile.as_deref(), method) {
                retry(profile, method);
            }
        }
    }
}

impl Drop for TempHideGuard {
    fn drop(&mut self) {
        self.release(
            |profile, method| unsafe { restore_icons(profile, method) },
            schedule_async_restore,
        );
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "desktop_icons_tests.rs"]
mod tests;
