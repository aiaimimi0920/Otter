//! UI-thread tutorial owner. Finishing drains committed clicks, cancelling revokes work;
//! neither joins a running worker on the ordinary application message path.
use super::{
    quick_access_dock::CaptureSuspendGuard,
    sop_capture_hud::{self as hud, HudAction, HudWindow, Notice, Phase},
    sop_capture_icons::HudButton,
    sop_capture_worker::{self as worker, Scope},
    sop_review_window, State,
};
use otter_core::{
    pin_interaction_policy::PinInteractionPolicy,
    sop_document::{SopDocument, SopRect, MAX_SOP_STEPS},
    wave3_prefs::{StepCapturePrefs, StepCropMode},
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::JoinHandle,
    time::Instant,
};
use windows::Win32::{Foundation::*, System::Com::CoCreateGuid, UI::WindowsAndMessaging::*};
#[path = "sop_capture_input.rs"]
mod input;
use input::Admission;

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
    Skipped(Notice),
}
thread_local! {
    static SESSION: RefCell<Option<ActiveSession>> = const { RefCell::new(None) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static STOPPING: Cell<bool> = const { Cell::new(false) };
    static PREFS: Cell<StepCapturePrefs> = Cell::new(StepCapturePrefs::default());
}
pub(super) fn occupied() -> bool {
    ACTIVE.get()
}
/// An explicit app exit is not permission to discard a recording. Keep the hook paused
/// throughout the nested dialog pump; no click on the prompt belongs in the guide.
pub(super) unsafe fn allow_exit() -> bool {
    let Some(session) = SESSION.take() else {
        return !occupied();
    };
    let state = session.hud.state;
    if let Some(hook) = &session.hook {
        hook.pause(true);
    }
    let discard = state.phase == Phase::Cancelling
        || super::modal_message::show(
            Some(session.hud.hwnd),
            crate::ui_text::text("sop-hud-confirm-hint"),
            crate::ui_text::text("tray-tutorial-capture"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES;
    if let Some(hook) = &session.hook {
        hook.pause(state.paused || state.phase != Phase::Recording || session.session_end.paused());
    }
    SESSION.set(Some(session));
    discard
}
pub(super) fn apply_prefs(prefs: StepCapturePrefs) {
    PREFS.set(prefs);
}
pub(super) fn prefs() -> StepCapturePrefs {
    PREFS.get()
}

struct SessionGuard {
    timer: usize,
}
impl Drop for SessionGuard {
    fn drop(&mut self) {
        if self.timer != 0 {
            unsafe {
                let _ = KillTimer(None, self.timer);
            }
        }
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
    failed: bool,
    capture_active: Rc<Cell<bool>>,
    session_end: Rc<super::session_end::Control>,
    policy: Rc<Cell<PinInteractionPolicy>>,
    initial: StepCapturePrefs,
    request_save: Rc<Cell<bool>>,
}
impl ActiveSession {
    fn cancel(&mut self) {
        self.hud.state.phase = Phase::Cancelling;
        self.cancel.store(true, Ordering::Release);
        self.hook.take();
    }
    unsafe fn close(mut self, shutdown: bool) {
        if shutdown {
            self.cancel();
        }
        self.hook.take();
        let joined = self.worker.join().is_ok();
        let snap = self.hud.state;
        hud::destroy_hud(&mut self.hud);
        if joined
            && snap.ready_for_review()
            && !self.failed
            && !self.doc.steps.is_empty()
            && sop_review_window::open_with_policy(
                self.doc,
                self.temp_dir.clone(),
                self.policy.clone(),
            )
            .is_some()
        {
            // Scope is a preference, never permission to bypass the next explicit picker.
            let desired = StepCapturePrefs {
                scope: snap.scope,
                crop_mode: snap.crop_mode,
            };
            if prefs() == self.initial && desired != self.initial {
                apply_prefs(desired);
                self.request_save.set(true);
            }
            return;
        }
        cleanup(&self.temp_dir, shutdown);
        if !shutdown && (!joined || self.failed || snap.phase != Phase::Cancelling) {
            warn(None, "sop-hud-failure");
        }
    }
    fn reconcile(&mut self, replies: usize) {
        if let Some(hook) = &self.hook {
            let (pending, notice) = hook.reconcile(self.doc.steps.len(), replies);
            self.hud.state.pending = pending;
            if let Some(reason) = notice {
                self.hud.state.notify(reason);
            }
        }
    }
    fn receive(&mut self) {
        let mut replies = 0;
        while let Ok(ev) = self.rx.try_recv() {
            replies += 1;
            match ev {
                WorkerEvent::Skipped(reason) => self.hud.state.skipped(reason),
                WorkerEvent::StepAdded {
                    title,
                    frame_ref,
                    frame_size,
                    click_pt,
                    control_box,
                    crop,
                } => {
                    if self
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
                        .is_none()
                    {
                        self.failed = true;
                    }
                    self.hud.state.step_count = self.doc.steps.len();
                }
            }
        }
        self.reconcile(replies);
    }
    unsafe fn choose_scope(&mut self) {
        let Some(hook) = self.hook.as_ref() else {
            return;
        };
        let Some(_guard) = super::file_dialog::Guard::begin(&self.capture_active) else {
            self.hud.state.notify(Notice::Target);
            return;
        };
        hook.pause(true);
        let _ = ShowWindow(self.hud.hwnd, SW_HIDE);
        let mut anchor = None;
        match Scope::select() {
            Ok(Some(scope)) => {
                self.hud.state.scope = scope.kind();
                self.hud.state.notice = None;
                anchor = scope.center();
                hook.scope(scope);
            }
            Err(()) => self.hud.state.notify(Notice::Target),
            Ok(None) => {}
        }
        if !STOPPING.get() && !self.session_end.ended() {
            hud::show_after_selection(self.hud.hwnd, anchor);
            self.hud.state.paused |= self.session_end.paused();
            hook.pause(self.hud.state.paused);
        }
    }
    unsafe fn action(&mut self, act: HudAction) {
        let Some(hook) = self.hook.as_ref() else {
            return;
        };
        let state = &mut self.hud.state;
        let btn = match act {
            HudAction::Button(btn) => btn,
            HudAction::Close if state.phase != Phase::ConfirmDiscard => HudButton::Cancel,
            HudAction::Close => return,
            HudAction::DisplayChanged => {
                hook.pause(true);
                state.paused = true;
                state.notify(Notice::Screen);
                return;
            }
        };
        if !state.enabled(btn) {
            return;
        }
        match btn {
            HudButton::Finish if state.phase == Phase::ConfirmDiscard => self.cancel(),
            HudButton::Cancel if state.phase == Phase::ConfirmDiscard => {
                state.phase = Phase::Recording;
                hook.pause(state.paused);
            }
            HudButton::Cancel if state.empty() => self.cancel(),
            HudButton::Cancel => {
                hook.pause(true);
                state.phase = Phase::ConfirmDiscard;
            }
            HudButton::Finish => {
                hook.pause(true);
                state.paused = true;
                state.phase = Phase::Finishing;
            }
            HudButton::Scope => self.choose_scope(),
            HudButton::CropMode => {
                state.crop_mode = state.crop_mode.toggle();
                hook.crop(state.crop_mode);
            }
            HudButton::Pause => {
                state.paused = !state.paused;
                hook.pause(state.paused);
            }
            HudButton::Snap => {
                state.notice = None;
                hook.snap();
                self.reconcile(0);
            }
        }
    }
}

unsafe fn warn(owner: Option<HWND>, key: &str) {
    super::modal_message::show(
        owner,
        crate::ui_text::text(key),
        crate::ui_text::text("tray-tutorial-capture"),
        MB_OK | MB_ICONWARNING,
    );
}
fn cleanup(dir: &Path, shutdown: bool) {
    if let Err(err) = std::fs::remove_dir_all(dir) {
        if err.kind() != std::io::ErrorKind::NotFound {
            eprintln!("native-sop-cleanup: {:?}", err.kind());
            if !shutdown {
                unsafe {
                    warn(None, "sop-hud-cleanup");
                }
            }
        }
    }
}
pub(super) unsafe fn start(owner: HWND, state: &State) {
    if sop_review_window::activate()
        || !super::capture_input::hotkey_available(state)
        || state.session_end.paused()
        || ACTIVE.replace(true)
    {
        return;
    }
    STOPPING.set(false);
    let mut active = SessionGuard { timer: 0 };
    let Some(_guard) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let qa = CaptureSuspendGuard::enter();
    let chosen = Scope::select();
    if STOPPING.get() || !state.lifetime.owns(owner) || state.session_end.paused() {
        return;
    }
    let scope = match chosen {
        Ok(Some(scope)) => scope,
        Ok(None) => return,
        Err(()) => {
            warn(Some(owner), "sop-hud-select-error");
            return;
        }
    };
    let report = || warn(Some(owner), "sop-hud-start-error");
    let Ok(guid) = CoCreateGuid() else {
        return report();
    };
    let temp_dir = std::env::temp_dir().join(format!("otter-sop-{guid:?}"));
    if std::fs::create_dir(&temp_dir).is_err() {
        return report();
    }
    let initial = prefs();
    let crop = initial.crop_mode;
    let Ok(mut hud) = hud::create_hud(scope.kind(), crop) else {
        cleanup(&temp_dir, false);
        return report();
    };
    let (events, replies) = mpsc::sync_channel(MAX_SOP_STEPS);
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let dir = temp_dir.clone();
    let zh = crate::ui_text::current_language()
        == crate::display_language::DisplayLanguage::SimplifiedChinese;
    // A thread timer keeps the exit drain alive even after unexpected destruction of the HUD.
    active.timer = SetTimer(None, 0, 80, None);
    let init = || -> Option<_> {
        if active.timer == 0
            || STOPPING.get()
            || !state.lifetime.owns(owner)
            || state.session_end.paused()
        {
            return None;
        }
        let (hook, rx) = Admission::start(hud.hwnd, scope, crop)?;
        let worker = std::thread::Builder::new()
            .name("otter-sop-capture".into())
            .spawn(move || worker::run(rx, events, signal, dir, zh))
            .ok()?;
        Some((hook, worker))
    };
    let Some((hook, worker)) = init() else {
        hud::destroy_hud(&mut hud);
        cleanup(&temp_dir, false);
        if !STOPPING.get() && state.lifetime.owns(owner) {
            report();
        }
        return;
    };
    SESSION.set(Some(ActiveSession {
        _active: active,
        _qa: qa,
        hud,
        hook: Some(hook),
        rx: replies,
        cancel,
        worker,
        temp_dir,
        doc: SopDocument::new(crate::ui_text::text("sop-title-default")),
        failed: false,
        capture_active: state.capture_active.clone(),
        session_end: state.session_end.clone(),
        policy: state.pin_interaction.clone(),
        initial,
        request_save: state.wave3_prefs_update_requested.clone(),
    }));
}

pub(super) unsafe fn poll() {
    let Some(mut sess) = SESSION.take() else {
        return;
    };
    let before = sess.hud.state;
    if before
        .notice
        .is_some_and(|(_, expiry)| Instant::now() >= expiry)
    {
        sess.hud.state.notice = None;
    }
    // Observe termination before draining so a last send cannot race the review snapshot.
    let finished = sess.worker.is_finished();
    let action = (!sess.session_end.paused())
        .then(hud::take_action)
        .flatten();
    // Linearize Finish before draining this cycle's replies: a just-failed last step
    // must leave the paused strip visible, even when earlier steps succeeded.
    let finishing = matches!(action, Some(HudAction::Button(HudButton::Finish)));
    if finishing {
        sess.reconcile(0);
        sess.action(HudAction::Button(HudButton::Finish));
    }
    sess.receive();
    if !finishing {
        if let Some(act) = action {
            sess.action(act);
        }
    }
    if STOPPING.get() || sess.session_end.ended() {
        sess.close(true);
        return;
    }
    if sess.failed || !hud::available(sess.hud.hwnd) || (finished && sess.hook.is_some()) {
        sess.failed = true;
        sess.cancel();
    }
    if sess.hud.state.ready_for_review() {
        sess.hook.take();
    }
    if finished && !sess.session_end.paused() {
        sess.close(false);
        return;
    }
    if before != sess.hud.state && !sess.failed {
        hud::sync_hud(&sess.hud);
    }
    SESSION.set(Some(sess));
}
pub(super) fn shutdown() {
    STOPPING.set(true);
    if let Some(sess) = SESSION.take() {
        unsafe {
            sess.close(true);
        }
    }
}
