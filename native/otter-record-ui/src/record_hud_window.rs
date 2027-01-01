//! Modeless recording strip (`Hud`):
//! - Window lifecycle, countdown/hotkey message dispatch, and timer status refresh.
use super::*;
use crate::modal_shell;
use std::cell::{Cell, RefCell};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
pub const TIMER: usize = 0x230b;

#[derive(Default)]
pub struct UiState {
    pub hwnd: Cell<Option<HWND>>,
    pub preparing: std::rc::Rc<Cell<bool>>,
    pub interactive: Cell<bool>,
    pub live_rect: Cell<Option<RECT>>,
    pub monitor_bounds: Cell<Option<RECT>>,
    pub countdown_enabled: Cell<bool>,
    pub(in crate::record_entry) countdown_overlay: RefCell<Option<countdown::CountdownOverlay>>,
    pub last_readout: Cell<Option<(u64, bool, bool, bool, u64, u16)>>,
    pub previous_region: Cell<Option<RECT>>,
    // A selected 1080p crop can occupy every pixel of a 1080p monitor without
    // turning the user's explicit Region choice back into Fullscreen.
    explicit_region: Cell<bool>,
    pub docked_bottom: Cell<bool>,
    pub work_area: Cell<Option<RECT>>,
    popup: popup::Popup,
    pub(in crate::record_entry) frame_overlay: RefCell<Option<frame::FrameOverlay>>,
    pub(in crate::record_entry) webcam_preview:
        RefCell<Option<std::rc::Rc<webcam_preview::WebcamPreview>>>,
    pub webcam_session: RefCell<Option<otter_media::record_webcam_capture::WebcamSession>>,
    pub webcam_device: RefCell<Option<otter_media::record_webcam_capture::WebcamDeviceInfo>>,
    camera: controls::webcam_menu::Devices,
    pub board_session: RefCell<Option<Box<dyn crate::BoardSession>>>,
    pub(in crate::record_entry) burnin_hook: RefCell<Option<burnin_hook::BurninHook>>,
    theme: theme::FontPool,
}

pub struct Hud {
    pub(in crate::record_entry) hint: hints::Display,
    pub launch: Box<dyn Fn(RECT, u32, Arc<Controls>) -> io::Result<CaptureJob<Recording>>>,
    pub rect: RECT,
    pub window: Option<WindowTarget>,
    pub work: RECT,
    pub flags: Arc<Controls>,
    pub fps: Cell<u32>,
    pub(in crate::record_entry) last_status: Cell<Option<layout::Status>>,
    pub closing: Cell<bool>,
    pub job: RefCell<Option<CaptureJob<Recording>>>,
    pub output: RefCell<Option<Result<Option<Recording>>>>,
    pub ui: UiState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Ready,
    Countdown,
    Recording,
    Paused,
}

impl Phase {
    fn live(self) -> bool {
        matches!(self, Self::Recording | Self::Paused)
    }
}

impl Hud {
    fn phase(&self) -> Phase {
        if self.job.borrow().is_some() {
            if self.flags.pause.load(Ordering::Acquire) {
                Phase::Paused
            } else {
                Phase::Recording
            }
        } else if self.ui.countdown_overlay.borrow().is_some() {
            Phase::Countdown
        } else {
            Phase::Ready
        }
    }

    fn fullscreen(&self) -> bool {
        !self.ui.explicit_region.get() && self.covers_monitor()
    }

    fn covers_monitor(&self) -> bool {
        self.window.is_none()
            && self.active_rect() == self.ui.monitor_bounds.get().unwrap_or(self.work)
    }

    fn more_count(&self) -> u8 {
        let zoom = self.flags.auto_zoom_enabled.load(Ordering::Acquire)
            && !self.flags.direct_mp4.load(Ordering::Acquire);
        zoom as u8 + self.ui.countdown_enabled.get() as u8 + self.fullscreen() as u8
    }

    pub fn active_rect(&self) -> RECT {
        self.ui.live_rect.get().unwrap_or(self.rect)
    }
}

#[path = "record_hint_badge.rs"]
pub(super) mod badge;
#[path = "record_hud_controls.rs"]
mod controls;
#[path = "record_countdown_overlay.rs"]
pub(super) mod countdown;
#[path = "record_frame_overlay.rs"]
pub(super) mod frame;
#[path = "record_hud_layout.rs"]
mod layout;
#[path = "record_hud_paint.rs"]
mod paint;
#[path = "record_hud_popup.rs"]
mod popup;
#[path = "record_hud_theme.rs"]
mod theme;
#[path = "record_webcam_preview.rs"]
pub(super) mod webcam_preview;
use controls::{
    cleanup_and_revoke, command, on_frame_resized, remove_hook, start_recording_now,
    sync_live_overlays, teardown_overlays,
};
pub use layout::template;
#[cfg(test)]
pub(super) use layout::STRIP_W_DIP;
use layout::{init, status};

unsafe fn on_timer(h: HWND, s: &Hud) -> Result<()> {
    if !s.closing.get() {
        hints::protected(h)?;
        sync_live_overlays(h, s);
    }
    let ready = s.job.borrow_mut().as_mut().and_then(CaptureJob::take_ready);
    if let Some(out) = ready {
        teardown_overlays(s);
        s.flags.burn.end();
        s.hint.revoke(h, &s.flags.proof);
        let output = if s.closing.get() {
            Ok(None)
        } else {
            out.map(Some).map_err(fail)
        };
        s.output.borrow_mut().get_or_insert(output);
        DestroyWindow(h)
    } else if !s.closing.get() {
        status(h, s).and_then(|()| s.hint.refresh(h, &s.flags.proof))
    } else {
        Ok(())
    }
}

pub unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Hud).as_ref() else {
        return 0;
    };
    let r = match msg {
        WM_INITDIALOG => {
            s.ui.hwnd.set(Some(h));
            appearance::attach(h).and_then(|()| init(h, s))
        }
        frame::MSG_FRAME_RESIZED => {
            on_frame_resized(h, s);
            return 1;
        }
        WM_ERASEBKGND if wp.0 != 0 => {
            s.ui.theme.sync_tooltip();
            paint::paint_backdrop(h, HDC(wp.0 as _), s);
            return 1;
        }
        WM_DRAWITEM if lp.0 != 0 => {
            return paint::draw_item(h, s, &*(lp.0 as *const DRAWITEMSTRUCT)) as isize
        }
        WM_DPICHANGED => {
            // A geometry failure must not travel down the worker-cancellation path.
            if let Err(error) = layout::sync_dpi(h, s) {
                eprintln!("native-record-hud-dpi: {error}");
            }
            return 1;
        }
        WM_CLOSE | WM_DISPLAYCHANGE => command(h, s, 2),
        WM_POWERBROADCAST if wp.0 == PBT_APMSUSPEND as usize => command(h, s, 2),
        WM_ACTIVATEAPP if wp.0 == 0 => {
            popup::close(s);
            consent::clear(h, &s.flags);
            s.hint.revoke(h, &s.flags.proof);
            Ok(())
        }
        WM_COMMAND if wp.0 == 2 && lp.0 == 0 && s.ui.popup.is_open() => {
            popup::close(s);
            Ok(())
        }
        WM_COMMAND if (wp.0 == 2 && lp.0 == 0) || hints::own_button(h, wp, lp) => {
            let id = wp.0 & 0xffff;
            if let Some(panel) = popup::Panel::for_trigger(id as i32) {
                popup::toggle(h, s, panel);
                Ok(())
            } else {
                popup::close(s);
                command(h, s, id)
            }
        }
        WM_CONTEXTMENU => match controls::webcam_menu::handle_context_menu(h, s, lp) {
            Ok(true) => Ok(()),
            Ok(false) => return 0,
            Err(e) => Err(e),
        },
        webcam_preview::MSG_WEBCAM_MENU => {
            popup::toggle(h, s, popup::Panel::Webcam);
            Ok(())
        }
        countdown::MSG_COUNTDOWN_CANCEL | countdown::MSG_COUNTDOWN_DONE => {
            if !countdown::consume(&s.ui.countdown_overlay, wp, lp) {
                return 1;
            }
            let ready = !s.closing.get() && s.job.borrow().is_none();
            if msg == countdown::MSG_COUNTDOWN_DONE && ready {
                start_recording_now(h, s)
            } else {
                layout::refresh_controls(h, s)
            }
        }
        burnin_hook::MSG_HOTKEY_STOP if s.job.borrow().is_some() => command(h, s, 13),
        burnin_hook::MSG_HOTKEY_PAUSE if s.job.borrow().is_some() => command(h, s, 12),
        burnin_hook::MSG_HOTKEY_FOLLOW if s.job.borrow().is_some() => {
            command(h, s, layout::ID_FOLLOW_CURSOR as usize)
        }
        hints::ENDED => {
            if s.flags.proof.ended() {
                remove_hook(s);
                controls::webcam_menu::stop_webcam(h, s);
                s.flags.burn.end();
                consent::clear(h, &s.flags);
                s.hint.revoke(h, &s.flags.proof);
            }
            Ok(())
        }
        WM_TIMER if wp.0 == TIMER => on_timer(h, s),
        WM_NCDESTROY => {
            s.ui.hwnd.set(None);
            s.ui.preparing.set(false);
            cleanup_and_revoke(h, s);
            s.ui.theme.clear();
            SetWindowLongPtrW(h, USER, 0);
            // Destruction can occur in a nested capture loop, outside the host dispatch.
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            return 0;
        }
        _ => return 0,
    };
    let Err(e) = r else { return 1 };
    cleanup_and_revoke(h, s);
    s.output.replace(Some(Err(e)));
    if let Some(job) = s.job.borrow().as_ref().filter(|job| job.pending()) {
        s.closing.set(true);
        job.cancel();
    } else {
        let _ = DestroyWindow(h);
    }
    1
}

pub unsafe fn prepare(
    rect: RECT,
    work: RECT,
    window: Option<WindowTarget>,
    auto_zoom_prefs: otter_core::wave3_prefs::AutoZoomPrefs,
) -> Hud {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor_bounds = GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut mi)
        .as_bool()
        .then_some(mi.rcMonitor);
    let source = window.clone();
    let ui = UiState::default();
    ui.interactive.set(true);
    ui.monitor_bounds.set(monitor_bounds);
    let flags: Arc<Controls> = Default::default();
    flags
        .auto_zoom_enabled
        .store(auto_zoom_prefs.enabled, Ordering::Release);
    flags
        .smooth_cursor
        .store(auto_zoom_prefs.smooth_cursor, Ordering::Release);
    Hud {
        hint: Default::default(),
        launch: Box::new(move |rect, fps, flags| worker(rect, source.clone(), fps, flags)),
        window,
        rect,
        work,
        flags,
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui,
    }
}

#[cfg(test)]
#[path = "presentation_input_hud_tests.rs"]
mod hint_tests;
#[cfg(test)]
#[path = "record_hud_tests.rs"]
mod tests;
