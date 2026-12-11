//! Region Recording 2.0 modal controller (`Hud`):
//! - Window lifecycle, countdown/hotkey message dispatch, and timer status refresh.
use super::*;
use crate::desktop::{
    modal_shell, overlay_board_dock::DockEdge, overlay_board_window::OverlayWindowSession,
};
use std::cell::{Cell, RefCell};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
pub(super) const TIMER: usize = 0x230b;

#[derive(Default)]
pub(super) struct UiState {
    pub interactive: Cell<bool>,
    pub live_rect: Cell<Option<RECT>>,
    pub monitor_bounds: Cell<Option<RECT>>,
    pub countdown_enabled: Cell<bool>,
    pub countdown_overlay: RefCell<Option<countdown::CountdownOverlay>>,
    pub last_readout: Cell<Option<(u64, bool, bool, bool, u64, u16)>>,
    pub user_moved: Cell<bool>,
    pub dock_edge: Cell<Option<DockEdge>>,
    pub collapsed: Cell<bool>,
    pub expanded_origin: Cell<POINT>,
    pub expanded_size: Cell<(i32, i32)>,
    pub leave_since: Cell<Option<Instant>>,
    pub hover_since: Cell<Option<Instant>>,
    pub tracking_leave: Cell<bool>,
    pub dragging: Cell<Option<POINT>>,
    pub frame_overlay: RefCell<Option<frame::FrameOverlay>>,
    pub webcam_preview: RefCell<Option<std::rc::Rc<webcam_preview::WebcamPreview>>>,
    pub webcam_session: RefCell<Option<otter_media::record_webcam_capture::WebcamSession>>,
    pub webcam_device: RefCell<Option<otter_media::record_webcam_capture::WebcamDeviceInfo>>,
    pub board_session: RefCell<Option<OverlayWindowSession>>,
    pub burnin_hook: RefCell<Option<burnin_hook::BurninHook>>,
    theme: theme::FontPool,
}

pub(super) struct Hud {
    pub(super) hint: hints::Display,
    pub(super) launch: Box<dyn Fn(RECT, u32, Arc<Controls>) -> io::Result<CaptureJob<Recording>>>,
    pub(super) rect: RECT,
    pub(super) window: Option<WindowTarget>,
    pub(super) work: RECT,
    pub(super) flags: Arc<Controls>,
    pub(super) fps: Cell<u32>,
    pub(super) last_status: Cell<Option<layout::Status>>,
    pub(super) closing: Cell<bool>,
    pub(super) job: RefCell<Option<CaptureJob<Recording>>>,
    pub(super) output: RefCell<Option<Result<Option<Recording>>>>,
    pub(super) ui: UiState,
}

impl Hud {
    pub(super) fn active_rect(&self) -> RECT {
        self.ui.live_rect.get().unwrap_or(self.rect)
    }
}

#[path = "record_hint_badge.rs"]
pub(super) mod badge;
#[path = "record_hud_collapse.rs"]
pub(super) mod collapse;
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
#[path = "record_hud_theme.rs"]
mod theme;
#[path = "record_webcam_preview.rs"]
pub(super) mod webcam_preview;
use controls::{
    cleanup_and_revoke, command, on_frame_resized, remove_hook, start_recording_now,
    sync_live_overlays, teardown_overlays,
};
#[cfg(test)]
use layout::outside;
pub(super) use layout::template;
#[cfg(test)]
pub(super) use layout::ACTIVE_W_DIP;
use layout::{init, status};

unsafe fn on_timer(h: HWND, s: &Hud) -> Result<()> {
    if !s.closing.get() {
        hints::protected(h)?;
        sync_live_overlays(h, s);
        if s.job.borrow().is_some() {
            collapse::tick_collapse(h, s);
        }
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
        EndDialog(h, 1)
    } else if !s.closing.get() {
        status(h, s).and_then(|()| s.hint.refresh(h, &s.flags.proof))
    } else {
        Ok(())
    }
}

pub(super) unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Hud).as_ref() else {
        return 0;
    };
    if let Some(res) = collapse::handle_pointer(h, s, msg, lp) {
        return res;
    }
    let r = match msg {
        WM_INITDIALOG => init(h, s),
        frame::MSG_FRAME_RESIZED => {
            on_frame_resized(h, s);
            return 1;
        }
        WM_ERASEBKGND if wp.0 != 0 => {
            paint::paint_backdrop(h, HDC(wp.0 as _), s);
            return 1;
        }
        WM_DRAWITEM if lp.0 != 0 => {
            return paint::draw_item(h, s, &*(lp.0 as *const DRAWITEMSTRUCT)) as isize
        }
        WM_DPICHANGED if s.window.is_some() => {
            s.ui.theme.sync_dpi(h);
            return 0;
        }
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
        WM_CONTEXTMENU => match controls::webcam_menu::handle_context_menu(h, s, lp) {
            Ok(true) => Ok(()),
            Ok(false) => return 0,
            Err(e) => Err(e),
        },
        webcam_preview::MSG_WEBCAM_MENU => controls::webcam_menu::show_at_cursor(h, s),
        countdown::MSG_COUNTDOWN_CANCEL | countdown::MSG_COUNTDOWN_DONE => {
            if !countdown::consume(&s.ui.countdown_overlay, wp, lp) {
                return 1;
            }
            let ready = !s.closing.get() && s.job.borrow().is_none();
            if msg == countdown::MSG_COUNTDOWN_DONE && ready {
                start_recording_now(h, s)
            } else {
                controls::webcam_menu::stop_webcam(h, s);
                Ok(())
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
            cleanup_and_revoke(h, s);
            s.ui.theme.clear();
            SetWindowLongPtrW(h, USER, 0);
            return 0;
        }
        _ => return 0,
    };
    let Err(e) = r else { return 1 };
    cleanup_and_revoke(h, s);
    s.output.replace(Some(Err(e)));
    let has_job = s.job.borrow().is_some();
    if has_job {
        s.closing.set(true);
        s.job.borrow().as_ref().unwrap().cancel();
    } else {
        let _ = EndDialog(h, 0);
    }
    1
}

pub(super) unsafe fn show(
    owner: HWND,
    rect: RECT,
    work: RECT,
    window: Option<WindowTarget>,
) -> Result<Option<(Recording, RECT)>> {
    let tpl = template();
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
    if DialogBoxIndirectParamW(
        None,
        tpl.as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&hud as *const _ as isize),
    ) == -1
    {
        return Err(Error::from_win32());
    }
    let rect = hud.active_rect();
    let output = hud.output.into_inner().unwrap_or(Ok(None))?;
    Ok(output.map(|rec| (rec, rect)))
}

#[cfg(test)]
#[path = "presentation_input_hud_tests.rs"]
mod hint_tests;
#[cfg(test)]
#[path = "record_hud_tests.rs"]
mod tests;
