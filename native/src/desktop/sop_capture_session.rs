//! Session-scoped mouse hooks enqueue only identity and coordinates, never pixels or keys.
//! Finish closes admission and drains accepted steps. Cancel revokes in-flight work.
use super::{
    quick_access_dock::CaptureSuspendGuard,
    sop_capture_hud::{self as hud, HudAction, HudWindow},
    sop_capture_worker::{self as worker, Scope},
    sop_review_window, State,
};
use otter_core::{
    sop_document::{SopDocument, SopRect},
    wave3_prefs::{StepCapturePrefs, StepCropMode},
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{
        Com::CoCreateGuid, LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64,
    },
    UI::WindowsAndMessaging::*,
};

const DEBOUNCE_MS: u64 = 250;
pub(super) struct ClickEvent {
    pub scope: Scope,
    pub crop: StepCropMode,
    pub pt: POINT,
    pub hwnd: usize,
    pub pid: u32,
    // A drag or cancelled press disconnects this channel without a commit.
    pub release: mpsc::Receiver<()>,
}
pub(super) enum WorkerEvent {
    StepAdded {
        title: String,
        frame_ref: String,
        frame_size: (u32, u32),
        click_pt: (u32, u32),
        control_box: Option<SopRect>,
        crop: StepCropMode,
    },
    PrivacyBlocked,
}
struct Input {
    tx: mpsc::SyncSender<ClickEvent>,
    scope: Scope,
    crop: StepCropMode,
    hud: HWND,
    paused: bool,
    last_ms: u64,
    last: Option<POINT>,
    down: Option<(POINT, mpsc::SyncSender<()>)>,
}
impl Input {
    unsafe fn enqueue(&self, pt: POINT) -> Option<mpsc::SyncSender<()>> {
        let hwnd = GetAncestor(WindowFromPoint(pt), GA_ROOT);
        if hwnd.is_invalid() || hwnd == self.hud || !self.scope.accepts(hwnd, pt) {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 {
            return None;
        }
        let (commit, release) = mpsc::sync_channel(1);
        let event = ClickEvent {
            pt,
            hwnd: hwnd.0 as usize,
            pid,
            scope: self.scope.clone(),
            crop: self.crop,
            release,
        };
        if self.tx.try_send(event).is_err() {
            OVERFLOW.set(true);
            return None;
        }
        Some(commit)
    }
    unsafe fn mouse(&mut self, kind: u32, pt: POINT) {
        if self.paused {
            return;
        }
        if kind == WM_LBUTTONDOWN {
            self.down = None;
            if self.last_ms != 0 && GetTickCount64().saturating_sub(self.last_ms) < DEBOUNCE_MS {
                return;
            }
            self.down = self.enqueue(pt).map(|c| (pt, c));
        } else if self
            .down
            .as_ref()
            .is_some_and(|(p, _)| p.x.abs_diff(pt.x) > 4 || p.y.abs_diff(pt.y) > 4)
        {
            self.down = None;
        } else if kind == WM_LBUTTONUP {
            if let Some((p, commit)) = self.down.take() {
                self.last_ms = GetTickCount64();
                self.last = Some(p);
                let _ = commit.try_send(());
            }
        }
    }
}
thread_local! {
    static INPUT: RefCell<Option<Input>> = const { RefCell::new(None) };
    static SESSION: RefCell<Option<ActiveSession>> = const { RefCell::new(None) };
    static ACTIVE:Cell<bool>=const{Cell::new(false)};
    static OVERFLOW:Cell<bool>=const{Cell::new(false)};
}
struct Admission(HHOOK);
impl Drop for Admission {
    fn drop(&mut self) {
        INPUT.with_borrow_mut(|input| {
            input.take();
        });
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
    }
}
struct SessionGuard;
impl Drop for SessionGuard {
    fn drop(&mut self) {
        ACTIVE.set(false);
    }
}
struct ActiveSession {
    _active: SessionGuard,
    _qa: CaptureSuspendGuard,
    hud: HudWindow,
    hook: Option<Admission>,
    rx: mpsc::Receiver<WorkerEvent>,
    cancel: Arc<AtomicBool>,
    worker: JoinHandle<()>,
    temp_dir: PathBuf,
    doc: SopDocument,
}
impl ActiveSession {
    fn close(mut self, review: bool) {
        self.hook.take();
        if !review {
            self.cancel.store(true, Ordering::Release);
        }
        let joined = self.worker.join().is_ok();
        hud::destroy_hud(&mut self.hud);
        if review
            && joined
            && unsafe { sop_review_window::open(self.doc, self.temp_dir.clone()) }.is_some()
        {
            return;
        }
        let _ = std::fs::remove_dir_all(&self.temp_dir);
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

pub(super) unsafe fn start(owner: HWND, state: &State) {
    if sop_review_window::activate() || ACTIVE.replace(true) {
        return;
    }
    let active = SessionGuard;
    let qa = CaptureSuspendGuard::enter();
    let Some(scope) = Scope::select() else {
        return;
    };
    if !state.lifetime.owns(owner) || state.session_end.paused() {
        return;
    }
    let Ok(guid) = CoCreateGuid() else {
        return;
    };
    let temp_dir = std::env::temp_dir().join(format!("otter-sop-{guid:?}"));
    if std::fs::create_dir(&temp_dir).is_err() {
        return;
    }
    let crop = StepCapturePrefs::default().crop_mode;
    let Ok(mut hud) = hud::create_hud(scope.kind(), crop) else {
        let _ = std::fs::remove_dir(&temp_dir);
        return;
    };
    let (tx, rx) = mpsc::sync_channel(16);
    let (events, replies) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let dir = temp_dir.clone();
    let zh = crate::ui_text::current_language()
        == crate::display_language::DisplayLanguage::SimplifiedChinese;
    let init = || -> Option<_> {
        // A window timer also wakes the app for worker replies and shield expiry when the user is idle.
        if SetTimer(Some(hud.hwnd), 1, 80, None) == 0 {
            return None;
        }
        let module = GetModuleHandleW(None).ok()?;
        let hook = Admission(
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), Some(module.into()), 0).ok()?,
        );
        let worker = std::thread::Builder::new()
            .name("otter-sop-capture".into())
            .spawn(move || worker::run(rx, events, signal, dir, zh))
            .ok()?;
        Some((hook, worker))
    };
    let Some((hook, worker)) = init() else {
        hud::destroy_hud(&mut hud);
        let _ = std::fs::remove_dir(&temp_dir);
        return;
    };
    OVERFLOW.set(false);
    INPUT.with_borrow_mut(|i| {
        *i = Some(Input {
            tx,
            scope,
            crop,
            hud: hud.hwnd,
            paused: false,
            last_ms: 0,
            last: None,
            down: None,
        })
    });
    let doc = SopDocument::new(crate::ui_text::text("sop-title-default"));
    SESSION.with_borrow_mut(|s| {
        *s = Some(ActiveSession {
            _active: active,
            _qa: qa,
            hud,
            hook: Some(hook),
            rx: replies,
            cancel,
            worker,
            temp_dir,
            doc,
        })
    });
}

pub(super) unsafe fn poll() {
    let Some(mut sess) = SESSION.with_borrow_mut(Option::take) else {
        return;
    };
    // Check termination *before* draining so a last send cannot race the review snapshot.
    let finished = sess.worker.is_finished();
    let mut dirty = false;
    while let Ok(ev) = sess.rx.try_recv() {
        match ev {
            WorkerEvent::PrivacyBlocked => {
                sess.hud.state.shield_until = Some(Instant::now() + Duration::from_millis(1400));
                dirty = true;
            }
            WorkerEvent::StepAdded {
                title,
                frame_ref,
                frame_size,
                click_pt,
                control_box,
                crop,
            } => {
                if sess
                    .doc
                    .push(
                        title,
                        "",
                        frame_ref,
                        frame_size,
                        click_pt,
                        control_box,
                        crop,
                    )
                    .is_some()
                {
                    sess.hud.state.step_count = sess.doc.steps.len();
                    dirty = true;
                }
            }
        }
    }
    if sess
        .hud
        .state
        .shield_until
        .is_some_and(|t| Instant::now() >= t)
    {
        sess.hud.state.shield_until = None;
        dirty = true;
    }

    if finished {
        sess.close(true);
        return;
    }
    if OVERFLOW.replace(false) {
        sess.hud.state.shield_until = Some(Instant::now() + Duration::from_millis(1400));
        dirty = true;
    }
    if let Some(act) = hud::take_action() {
        dirty = true;
        match act {
            HudAction::Cancel => {
                sess.close(false);
                return;
            }
            HudAction::Finish => {
                sess.hook.take();
                sess.hud.state.paused = true;
            }
            _ if sess.hook.is_none() => {}
            HudAction::ToggleScope => {
                set_paused(true);
                let _ = ShowWindow(sess.hud.hwnd, SW_HIDE);
                let chosen = Scope::select();
                let _ = ShowWindow(sess.hud.hwnd, SW_SHOWNOACTIVATE);
                if let Some(scope) = chosen {
                    sess.hud.state.scope = scope.kind();
                    INPUT.with_borrow_mut(|s| {
                        if let Some(i) = s {
                            i.scope = scope;
                            i.last = None;
                        }
                    });
                }
                set_paused(sess.hud.state.paused);
            }
            HudAction::ToggleCrop => {
                sess.hud.state.crop_mode = sess.hud.state.crop_mode.toggle();
                INPUT.with_borrow_mut(|s| {
                    if let Some(i) = s {
                        i.crop = sess.hud.state.crop_mode;
                    }
                });
            }
            HudAction::TogglePause => {
                sess.hud.state.paused = !sess.hud.state.paused;
                set_paused(sess.hud.state.paused);
            }
            HudAction::ManualSnap => INPUT.with_borrow(|s| {
                if let Some(i) = s {
                    let point = i.last.or_else(|| i.scope.center());
                    if let Some(commit) = point.and_then(|pt| i.enqueue(pt)) {
                        let _ = commit.try_send(());
                    } else {
                        OVERFLOW.set(true);
                    }
                }
            }),
        }
    }
    if dirty {
        hud::sync_hud(&mut sess.hud);
    }
    SESSION.with_borrow_mut(|s| *s = Some(sess));
}
fn set_paused(value: bool) {
    INPUT.with_borrow_mut(|s| {
        if let Some(i) = s {
            i.paused = value;
            i.down = None;
        }
    });
}
pub(super) fn shutdown() {
    if let Some(sess) = SESSION.with_borrow_mut(Option::take) {
        sess.close(false);
    }
}
