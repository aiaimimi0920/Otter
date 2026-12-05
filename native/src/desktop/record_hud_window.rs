//! Region Recording 2.0 modal controller (`Hud`):
//! - Two-phase modern right-angle dark UI (Prepare Panel -> Active Recording Capsule)
//! - 8-handle region fine-tuning + Fullscreen switch + 3s countdown + Live `OverlayBoard` annotation
//! - Instant atomic repaint (`present_atomic`) on every click + draggable active capsule with 4-edge auto-collapse!
use super::*;
use crate::desktop::{
    modal_shell, overlay_board_dock::DockEdge, overlay_board_window::OverlayWindowSession,
};
use std::cell::{Cell, RefCell};
use windows::Win32::UI::{Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::EnableWindow};

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const TIMER: usize = 0x230b;

#[derive(Default)]
struct UiState {
    pub interactive: Cell<bool>,
    pub live_rect: Cell<Option<RECT>>,
    pub monitor_bounds: Cell<Option<RECT>>,
    pub countdown_enabled: Cell<bool>,
    pub countdown_until: Cell<Option<Instant>>,
    pub last_countdown_rem: Cell<Option<u64>>,
    pub last_readout: Cell<Option<(u64, bool, bool, bool, u64)>>,
    pub user_moved: Cell<bool>,
    pub dock_edge: Cell<Option<DockEdge>>,
    pub collapsed: Cell<bool>,
    pub expanded_origin: Cell<POINT>,
    pub expanded_size: Cell<(i32, i32)>,
    pub leave_since: Cell<Option<Instant>>,
    pub tracking_leave: Cell<bool>,
    pub dragging: Cell<Option<POINT>>,
    pub frame_overlay: RefCell<Option<frame::FrameOverlay>>,
    pub board_session: RefCell<Option<OverlayWindowSession>>,
}

struct Hud {
    hint: hints::Display,
    launch: Box<dyn Fn(RECT, u32, Arc<Controls>) -> io::Result<CaptureJob<Recording>>>,
    rect: RECT,
    window: Option<WindowTarget>,
    work: RECT,
    flags: Arc<Controls>,
    fps: Cell<u32>,
    last_status: Cell<Option<layout::Status>>,
    closing: Cell<bool>,
    job: RefCell<Option<CaptureJob<Recording>>>,
    output: RefCell<Option<Result<Option<Recording>>>>,
    ui: UiState,
}

impl Hud {
    pub(super) fn active_rect(&self) -> RECT {
        self.ui.live_rect.get().unwrap_or(self.rect)
    }

    pub(super) fn remaining_countdown_secs(&self) -> Option<u64> {
        let until = self.ui.countdown_until.get()?;
        let now = Instant::now();
        if now >= until {
            Some(0)
        } else {
            Some(until.duration_since(now).as_millis().div_ceil(1000).max(1) as u64)
        }
    }
}

#[path = "record_hint_badge.rs"]
pub(super) mod badge;
#[path = "record_hud_collapse.rs"]
mod collapse;
#[path = "record_hud_controls.rs"]
mod controls;
#[path = "record_frame_overlay.rs"]
mod frame;
#[path = "record_hud_layout.rs"]
mod layout;
#[path = "record_hud_paint.rs"]
mod paint;
use controls::{enable_if_changed, set_audio_source, set_direct, set_fps};
#[cfg(test)]
use layout::outside;
use layout::{init, status, template, *};

unsafe fn start_recording_now(h: HWND, s: &Hud) -> Result<()> {
    s.ui.countdown_until.set(None);
    s.ui.last_countdown_rem.set(None);
    s.ui.last_readout.set(None);
    for id in [19, 14, 11, ID_AUDIO_MUTE, ID_AUDIO_SYS] {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            enable_if_changed(ctl, false);
        }
    }
    enable_if_changed(GetDlgItem(Some(h), 13)?, true);
    SetDlgItemTextW(h, 12, &HSTRING::from(ui_text::text("record-pause")))?;
    let target_rect = s.active_rect();
    s.job.replace(Some(
        (s.launch)(target_rect, s.fps.get(), s.flags.clone()).map_err(fail)?,
    ));
    if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
        fo.set_recording_state(true, false);
    }
    layout::enter_active_mode(h, s)?;
    s.hint.executed(h, &s.flags.proof, COMMAND)?;
    let _ = EnableWindow(GetDlgItem(Some(h), 18)?, true);
    Ok(())
}

unsafe fn command(h: HWND, s: &Hud, id: usize) -> Result<()> {
    if s.closing.get() || (s.flags.finish.load(Ordering::Acquire) && id != 2) {
        return Ok(());
    }
    match id as i32 {
        19 if s.job.borrow().is_none() => {
            let current = s.flags.direct_mp4.load(Ordering::Acquire);
            set_direct(h, s, !current)?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_MODE_TRIM if s.job.borrow().is_none() => {
            set_direct(h, s, false)?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_MODE_DIRECT if s.job.borrow().is_none() => {
            if s.fps.get() != 60 {
                set_fps(h, s, 60, true)?;
            } else {
                set_direct(h, s, true)?;
                status(h, s)?;
                modal_shell::present_atomic(h);
            }
        }
        ID_FULLSCREEN if s.job.borrow().is_none() && s.window.is_none() => {
            let full = s.ui.monitor_bounds.get().unwrap_or(s.work);
            s.ui.live_rect.set(Some(full));
            if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                fo.set_rect(full);
            }
            set_direct(h, s, s.flags.direct_mp4.load(Ordering::Acquire))?;
            layout::position(h, full, s.work, s)?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_FPS_15 | ID_FPS_30 | ID_FPS_60 if s.job.borrow().is_none() => {
            let target = match id as i32 {
                ID_FPS_15 => 15,
                ID_FPS_30 => 30,
                _ => 60,
            };
            set_fps(h, s, target, false)?;
        }
        ID_AUDIO_MUTE if s.job.borrow().is_none() => {
            set_audio_source(h, s, otter_runtime::record_session::audio::Source::Silent)?;
        }
        ID_DELAY_3S if s.job.borrow().is_none() => {
            let next = !s.ui.countdown_enabled.get();
            s.ui.countdown_enabled.set(next);
            if !next {
                s.ui.countdown_until.set(None);
            }
            modal_shell::present_atomic(h);
        }
        ID_REC_BOARD if s.job.borrow().is_some() => {
            let currently_open =
                s.ui.board_session
                    .borrow()
                    .as_ref()
                    .is_some_and(|b| !b.is_closed());
            if currently_open {
                s.ui.board_session.borrow_mut().take();
            } else {
                let bs = OverlayWindowSession::spawn(h, s.active_rect(), false, true, false)?;
                s.ui.board_session.replace(Some(bs));
            }
            modal_shell::present_atomic(h);
        }
        15 => s.hint.toggle(h, &s.flags.proof)?,
        18 if s.job.borrow().is_some() && !s.flags.pause.load(Ordering::Acquire) => {
            consent::click(h, &s.flags)?;
        }
        14 | ID_AUDIO_SYS if s.job.borrow().is_none() => {
            use otter_runtime::record_session::audio::Source;
            let next = {
                let cur = *s
                    .flags
                    .audio
                    .lock()
                    .map_err(|_| fail("audio control unavailable"))?;
                match cur {
                    Source::Silent => Source::Loopback,
                    Source::Loopback | Source::Microphone => Source::Silent,
                }
            };
            set_audio_source(h, s, next)?;
        }
        2 => {
            s.ui.countdown_until.set(None);
            s.ui.board_session.borrow_mut().take();
            s.ui.frame_overlay.borrow_mut().take();
            s.flags.burn.end();
            consent::clear(h, &s.flags);
            s.hint.revoke(h, &s.flags.proof);
            s.closing.set(true);
            if let Some(job) = s.job.borrow().as_ref() {
                job.cancel()
            } else {
                EndDialog(h, 0)?;
            }
        }
        11 if s.job.borrow().is_none() => {
            let next = match s.fps.get() {
                15 => 30,
                30 => 60,
                _ => 15,
            };
            set_fps(h, s, next, true)?;
        }
        12 if s.job.borrow().is_none() => {
            if s.ui.countdown_until.get().is_some() {
                s.ui.countdown_until.set(None);
                s.ui.last_countdown_rem.set(None);
                modal_shell::present_atomic(h);
            } else if s.ui.countdown_enabled.get() {
                s.ui.countdown_until
                    .set(Some(Instant::now() + Duration::from_secs(3)));
                s.ui.last_countdown_rem.set(Some(3));
                modal_shell::present_atomic(h);
            } else {
                start_recording_now(h, s)?;
            }
        }
        12 => {
            let prev = s.flags.pause.toggle();
            consent::clear(h, &s.flags);
            let _ = EnableWindow(GetDlgItem(Some(h), 18)?, prev);
            s.flags
                .edge(if prev { Edge::Resume } else { Edge::Pause })?;
            SetDlgItemTextW(
                h,
                12,
                &HSTRING::from(ui_text::text(if prev {
                    "record-pause"
                } else {
                    "record-resume"
                })),
            )?;
            if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                fo.set_recording_state(true, !prev);
            }
            if prev {
                s.hint.executed(h, &s.flags.proof, hints::RESUMED)?;
            } else {
                s.hint.clear(h, &s.flags.proof);
            }
            modal_shell::present_atomic(h);
        }
        13 if s.job.borrow().is_some() => {
            s.ui.board_session.borrow_mut().take();
            s.ui.frame_overlay.borrow_mut().take();
            s.flags.burn.end();
            consent::clear(h, &s.flags);
            let _ = EnableWindow(GetDlgItem(Some(h), 18)?, false);
            s.hint.revoke(h, &s.flags.proof);
            s.flags.edge(Edge::Stop)?;
            s.flags.finish.store(true, Ordering::Release);
            let _ = EnableWindow(GetDlgItem(Some(h), 12)?, false);
            modal_shell::present_atomic(h);
        }
        _ => {}
    }
    Ok(())
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Hud).as_ref() else {
        return 0;
    };
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        paint::paint_backdrop(h, HDC(wp.0 as _), s);
        return 1;
    }
    if msg == WM_DRAWITEM && lp.0 != 0 && paint::draw_item(h, s, &*(lp.0 as *const DRAWITEMSTRUCT))
    {
        return 1;
    }
    if matches!(
        msg,
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT
    ) {
        let dc = HDC(wp.0 as _);
        let bg = modal_shell::bgr(modal_shell::bg_modal());
        let _ = SetBkColor(dc, bg);
        let _ = SetTextColor(dc, modal_shell::bgr(modal_shell::text_main()));
        SetDCBrushColor(dc, bg);
        return GetStockObject(DC_BRUSH).0 as isize;
    }
    if let Some(res) = collapse::handle_pointer(h, s, msg, lp) {
        return res;
    }
    if msg == frame::MSG_FRAME_RESIZED {
        if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
            let next = fo.current_rect();
            s.ui.live_rect.set(Some(next));
            let _ = set_direct(h, s, s.flags.direct_mp4.load(Ordering::Acquire));
            let _ = layout::position(h, next, s.work, s);
            modal_shell::present_atomic(h);
        }
        return 1;
    }
    let r = match msg {
        WM_INITDIALOG => init(h, s),
        WM_DPICHANGED if s.window.is_some() => return 0,
        WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => command(h, s, 2),
        WM_POWERBROADCAST if wp.0 == PBT_APMSUSPEND as usize => command(h, s, 2),
        WM_ACTIVATEAPP if wp.0 == 0 => {
            consent::clear(h, &s.flags);
            s.hint.revoke(h, &s.flags.proof);
            Ok(())
        }
        WM_COMMAND if (wp.0 == 2 && lp.0 == 0) || hints::own_button(h, wp, lp) => {
            command(h, s, wp.0 & 0xffff)
        }
        hints::ENDED => {
            if s.flags.proof.ended() {
                s.flags.burn.end();
                consent::clear(h, &s.flags);
                s.hint.revoke(h, &s.flags.proof);
            }
            Ok(())
        }
        WM_TIMER if wp.0 == TIMER => (|| -> Result<()> {
            if hints::protected(h).is_err() {
                consent::clear(h, &s.flags);
            }
            if s.job.borrow().is_none() {
                if let Some(rem) = s.remaining_countdown_secs() {
                    if rem == 0 {
                        start_recording_now(h, s)?;
                    } else if s.ui.last_countdown_rem.replace(Some(rem)) != Some(rem) {
                        if let Ok(btn) = GetDlgItem(Some(h), 12) {
                            let _ = InvalidateRect(Some(btn), None, false);
                            let _ = UpdateWindow(btn);
                        }
                    }
                }
            } else {
                if s.ui
                    .board_session
                    .borrow()
                    .as_ref()
                    .is_some_and(|b| b.is_closed())
                {
                    s.ui.board_session.borrow_mut().take();
                    modal_shell::present_atomic(h);
                }
                collapse::tick_collapse(h, s);
            }
            let result = s.job.borrow_mut().as_mut().and_then(CaptureJob::take_ready);
            if let Some(out) = result {
                s.ui.board_session.borrow_mut().take();
                s.ui.frame_overlay.borrow_mut().take();
                s.flags.burn.end();
                s.hint.revoke(h, &s.flags.proof);
                if s.output.borrow().is_none() {
                    s.output.replace(Some(if s.closing.get() {
                        Ok(None)
                    } else {
                        out.map(Some).map_err(fail)
                    }));
                }
                EndDialog(h, 1)
            } else if !s.closing.get() {
                status(h, s).and_then(|()| s.hint.refresh(h, &s.flags.proof))
            } else {
                Ok(())
            }
        })(),
        WM_NCDESTROY => {
            s.ui.board_session.borrow_mut().take();
            s.ui.frame_overlay.borrow_mut().take();
            s.flags.burn.end();
            s.hint.revoke(h, &s.flags.proof);
            SetWindowLongPtrW(h, USER, 0);
            return 0;
        }
        _ => return 0,
    };
    if let Err(e) = r {
        s.ui.board_session.borrow_mut().take();
        s.ui.frame_overlay.borrow_mut().take();
        consent::clear(h, &s.flags);
        s.flags.burn.end();
        s.hint.revoke(h, &s.flags.proof);
        s.output.replace(Some(Err(e)));
        if let Some(job) = s.job.borrow().as_ref() {
            s.closing.set(true);
            job.cancel();
        } else {
            let _ = EndDialog(h, 0);
        }
    }
    1
}

pub(super) unsafe fn show(
    owner: HWND,
    rect: RECT,
    work: RECT,
    window: Option<WindowTarget>,
) -> Result<Option<(Recording, RECT)>> {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor_bounds = GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut mi)
        .ok()
        .ok()
        .map(|()| mi.rcMonitor);
    let source = window.clone();
    let ui = UiState::default();
    ui.interactive.set(true);
    ui.monitor_bounds.set(monitor_bounds);
    let hud = Hud {
        hint: Default::default(),
        launch: Box::new(move |rect, fps, flags| worker(rect, source.clone(), fps, flags)),
        window,
        rect,
        work,
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui,
    };
    let code = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&hud as *const _ as isize),
    );
    if code == -1 {
        return Err(Error::from_win32());
    }
    let final_rect = hud.active_rect();
    hud.output
        .into_inner()
        .unwrap_or(Ok(None))
        .map(|opt| opt.map(|rec| (rec, final_rect)))
}

#[cfg(test)]
#[path = "presentation_input_hud_tests.rs"]
mod hint_tests;
#[cfg(test)]
#[path = "record_hud_tests.rs"]
mod tests;
