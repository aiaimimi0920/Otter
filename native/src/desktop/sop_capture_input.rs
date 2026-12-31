//! Bounded, non-blocking mouse admission. The hook never probes UIA, captures or writes pixels.
use super::worker::preclick::{Feed, Shot};
use super::{hud, ClickEvent, Notice, Scope, StepCropMode, MAX_SOP_STEPS};
use std::{
    cell::RefCell,
    sync::{mpsc, Arc},
    thread::JoinHandle,
};
#[cfg(test)]
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetAncestor, GetWindowThreadProcessId, SetWindowsHookExW, UnhookWindowsHookEx,
    WindowFromPoint, GA_ROOT, HC_ACTION, HHOOK, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, PRF_CLIENT, WM_PRINTCLIENT, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

#[derive(Clone, Copy)]
struct Hit {
    pt: POINT,
    hwnd: HWND,
    pid: u32,
    ms: u64,
}
impl Hit {
    fn moved(self, point: POINT) -> bool {
        self.pt.x.abs_diff(point.x) > 4 || self.pt.y.abs_diff(point.y) > 4
    }
    fn repeats(self, previous: Self) -> bool {
        self.hwnd == previous.hwnd
            && self.pid == previous.pid
            && !previous.moved(self.pt)
            && self.ms.saturating_sub(previous.ms) < 250
    }
}
type Press = (Hit, mpsc::SyncSender<()>);
struct Input {
    feed: Arc<Feed>,
    tx: mpsc::SyncSender<ClickEvent>,
    scope: Scope,
    crop: StepCropMode,
    auto_mask: bool,
    hud: HWND,
    paused: bool,
    last: Option<Hit>,
    down: Option<Press>,
    pending: usize,
    count: usize,
    notice: Option<Notice>,
}
impl Input {
    fn new(tx: mpsc::SyncSender<ClickEvent>, scope: Scope, crop: StepCropMode, hud: HWND) -> Self {
        Self {
            feed: Feed::new(scope.clone()),
            tx,
            scope,
            crop,
            auto_mask: false,
            hud,
            paused: false,
            last: None,
            down: None,
            pending: 0,
            count: 0,
            notice: None,
        }
    }
    unsafe fn target(&self, pt: POINT) -> Option<Hit> {
        let hwnd = GetAncestor(WindowFromPoint(pt), GA_ROOT);
        if hwnd.is_invalid() || hwnd == self.hud || !self.scope.accepts(hwnd, pt) {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 {
            return None;
        }
        Some(Hit {
            pt,
            hwnd,
            pid,
            ms: GetTickCount64(),
        })
    }
    fn enqueue(&mut self, hit: Hit, manual: bool) -> Option<Press> {
        if !manual && self.last.is_some_and(|prev| hit.repeats(prev)) {
            return None;
        }
        // Include successful mouse-ups whose captures have not yet been acknowledged. An
        // uncommitted drag neither spends a step nor requires a reply from the worker.
        if self.count + self.pending >= MAX_SOP_STEPS {
            if self.pending > 0 {
                self.notice = Some(Notice::Busy);
            }
            return None;
        }
        let (commit, release) = mpsc::sync_channel(1);
        let event = ClickEvent {
            shot: if manual {
                Shot::Snap
            } else {
                Shot::Before(self.feed.freeze(&self.scope, hit.pt, hit.hwnd, hit.pid))
            },
            pt: hit.pt,
            hwnd: hit.hwnd.0 as usize,
            pid: hit.pid,
            scope: self.scope.clone(),
            crop: self.crop,
            auto_mask: self.auto_mask,
            release,
        };
        if self.tx.try_send(event).is_err() {
            self.notice = Some(Notice::Busy);
            return None;
        }
        Some((hit, commit))
    }
    fn commit(&mut self, (hit, commit): Press) {
        if commit.try_send(()).is_ok() {
            self.last = Some(hit);
            self.pending += 1;
        } else {
            self.notice = Some(Notice::Target);
        }
    }
    fn release_or_move(&mut self, kind: u32, pt: POINT) {
        if self.down.as_ref().is_some_and(|(hit, _)| hit.moved(pt)) {
            self.down = None;
        } else if kind == WM_LBUTTONUP {
            if let Some(press) = self.down.take() {
                self.commit(press);
            }
        }
    }
    unsafe fn mouse(&mut self, kind: u32, pt: POINT) {
        if self.paused
            || self.count >= MAX_SOP_STEPS
            || (kind != WM_LBUTTONDOWN && self.down.is_none())
        {
            return;
        }
        if crate::desktop::session_end::blocks_input(kind) || !hud::available(self.hud) {
            self.down = None;
            return;
        }
        if kind == WM_LBUTTONDOWN {
            self.down = None;
            if let Some(hit) = self.target(pt) {
                self.down = self.enqueue(hit, false);
            }
        } else {
            self.release_or_move(kind, pt);
        }
    }
    unsafe fn snap(&mut self) {
        self.down = None;
        // A bound window may have moved since the last click; never substitute a desktop copy.
        let hit = self
            .last
            .and_then(|hit| self.target(hit.pt))
            .or_else(|| self.scope.center().and_then(|p| self.target(p)));
        let Some(hit) = hit else {
            self.notice = Some(Notice::Target);
            return;
        };
        if let Some(press) = self.enqueue(hit, true) {
            self.commit(press);
        }
    }
}
thread_local! {static INPUT: RefCell<Option<Input>> = const {RefCell::new(None)};}

pub(super) struct Admission(HHOOK, Arc<Feed>);
impl Admission {
    pub unsafe fn start(
        hud: HWND,
        scope: Scope,
        crop: StepCropMode,
    ) -> Option<(Self, mpsc::Receiver<ClickEvent>, JoinHandle<()>)> {
        let (tx, rx) = mpsc::sync_channel(16);
        let module = GetModuleHandleW(None).ok()?;
        let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), Some(module.into()), 0).ok()?;
        let input = Input::new(tx, scope, crop, hud);
        let feed = input.feed.clone();
        let admission = Self(hook, feed.clone());
        INPUT.set(Some(input));
        let sampler = std::thread::Builder::new()
            .name("otter-sop-preclick".into())
            .spawn(move || feed.run())
            .ok()?;
        Some((admission, rx, sampler))
    }
    pub fn unavailable(&self) -> Option<Notice> {
        self.1.unavailable()
    }
    pub fn pause(&self, paused: bool) {
        INPUT.with_borrow_mut(|s| {
            if let Some(i) = s {
                if paused != i.paused {
                    i.feed
                        .select((!paused && i.count < MAX_SOP_STEPS).then(|| i.scope.clone()));
                }
                i.paused = paused;
                i.down = None;
            }
        });
    }
    pub fn scope(&self, scope: Scope) {
        INPUT.with_borrow_mut(|s| {
            if let Some(i) = s {
                i.scope = scope;
                if !i.paused {
                    i.feed.select(Some(i.scope.clone()));
                }
                i.last = None;
                i.down = None;
            }
        });
    }
    pub fn auto_mask(&self, enabled: bool) {
        INPUT.with_borrow_mut(|s| {
            if let Some(i) = s {
                i.auto_mask = enabled;
            }
        });
    }
    pub fn crop(&self, crop: StepCropMode) {
        INPUT.with_borrow_mut(|s| {
            if let Some(i) = s {
                i.crop = crop;
            }
        });
    }
    pub unsafe fn snap(&self) {
        INPUT.with_borrow_mut(|s| {
            if let Some(i) = s {
                i.snap();
            }
        });
    }
    pub fn reconcile(&self, count: usize, replies: usize) -> (usize, Option<Notice>) {
        INPUT.with_borrow_mut(|s| {
            let Some(i) = s else {
                return (0, None);
            };
            if count >= MAX_SOP_STEPS && i.count < MAX_SOP_STEPS {
                i.feed.select(None);
            }
            i.count = count;
            i.pending = i.pending.saturating_sub(replies);
            (i.pending, i.notice.take())
        })
    }
}
impl Drop for Admission {
    fn drop(&mut self) {
        INPUT.take();
        self.1.stop();
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
    }
}
unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && lp.0 != 0
        && matches!(wp.0 as u32, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE)
    {
        let data = &*(lp.0 as *const MSLLHOOKSTRUCT);
        if data.flags & 1 == 0 {
            INPUT.with(|slot| {
                if let Ok(mut guard) = slot.try_borrow_mut() {
                    if let Some(input) = guard.as_mut() {
                        input.mouse(wp.0 as u32, data.pt);
                    }
                }
            });
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "sop_capture_input_tests.rs"]
mod tests;
