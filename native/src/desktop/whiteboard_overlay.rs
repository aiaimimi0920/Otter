//! Explicit modal laser session. The only geometry source is the owner's
//! monitor; only local vectors, the trail and toolbar enter the surface.
use super::{composition::Composition, State};
use crate::desktop::foundation::*;
use crate::laser_trail::Trail;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
#[cfg(test)]
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, FrameRect, GetStockObject, InvalidateRect, UpdateWindow,
    BLACK_BRUSH, HBRUSH, PAINTSTRUCT, WHITE_BRUSH,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
pub(super) const COMMAND: usize = 0x230c;
const TIMER: usize = 0x230c;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const IDLE: u32 = 15_000;
const MAX_MS: u64 = 60_000;
struct Board {
    region: Option<region::Panel>,
    handoff: handoff::Origin,
    bounds: RECT,
    clock: Instant,
    trail: RefCell<Trail>,
    ink: RefCell<ink::Ink>,
    bar: RefCell<Option<toolbar::Bar>>,
    pass: Cell<Option<(super::pin_click_through::Styles, u64)>>,
    surface: RefCell<Option<Composition>>,
    period: Cell<u32>,
    idle_until: Cell<Option<u64>>,
    closed: Cell<bool>,
    error: Cell<Option<Error>>,
}
impl Board {
    fn new(bounds: RECT) -> Self {
        Self {
            region: None,
            handoff: Default::default(),
            bounds,
            clock: Instant::now(),
            trail: Default::default(),
            ink: Default::default(),
            bar: Default::default(),
            pass: Default::default(),
            surface: Default::default(),
            period: Cell::new(0),
            idle_until: Cell::new(None),
            closed: Cell::new(false),
            error: Default::default(),
        }
    }
    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }
    unsafe fn arm(&self, h: HWND, ms: u32) -> Result<()> {
        if self.period.get() != ms {
            if SetTimer(Some(h), TIMER, ms, None) == 0 {
                return Err(Error::from_win32());
            }
            self.period.set(ms);
        }
        Ok(())
    }
    unsafe fn release(&self, h: HWND) {
        self.idle_until.set(None);
        self.closed.set(true);
        if let Some(r) = &self.region {
            r.invalidate_edit();
            r.stream.take();
            let _ = KillTimer(Some(h), region::stream::TICK);
        }
        if self.period.replace(0) != 0 {
            let _ = KillTimer(Some(h), TIMER);
        }
        self.trail.borrow_mut().clear();
        self.ink.replace(Default::default());
        self.bar.take();
        self.pass.take(); // styles belong to this HWND, which is being destroyed
        self.surface.borrow_mut().take();
    }
    unsafe fn end(&self, h: HWND) {
        if !self.closed.get() {
            self.release(h);
            let _ = EndDialog(h, 1);
        }
    }
    unsafe fn initialize(&self, h: HWND) -> Result<()> {
        if self.region.is_some() {
            SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
            let mut affinity = 0;
            GetWindowDisplayAffinity(h, &mut affinity)?;
            if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
                return Err(E_ABORT.into());
            }
        }
        let r = self.bounds;
        let (w, hgt) = (r.right.checked_sub(r.left), r.bottom.checked_sub(r.top));
        let (Some(width), Some(height)) = (w.filter(|w| *w > 0), hgt.filter(|h| *h > 0)) else {
            return Err(E_INVALIDARG.into());
        };
        SetPropW(h, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            width,
            height,
            SWP_NOACTIVATE,
        )?;
        if self.region.is_some() {
            let mut origin = POINT::default();
            let mut client = RECT::default();
            GetClientRect(h, &mut client)?;
            if !ClientToScreen(h, &mut origin).as_bool()
                || (origin.x, origin.y, client.right, client.bottom)
                    != (r.left, r.top, width, height)
            {
                return Err(E_ABORT.into());
            }
        }
        self.surface.replace(Some(Composition::new(
            h,
            D2D_SIZE_U {
                width: width as u32,
                height: height as u32,
            },
        )?));
        self.bar.replace(Some(toolbar::Bar::new()?));
        self.paint(0)?;
        if self
            .region
            .as_ref()
            .is_some_and(|r| r.stream.borrow().source.is_some())
            && SetTimer(Some(h), region::stream::TICK, region::stream::PERIOD, None) == 0
        {
            return Err(Error::from_win32());
        }
        self.idle(h, self.now())
    }
}
#[path = "whiteboard_ink.rs"]
mod ink;
#[path = "whiteboard_region.rs"]
pub(in crate::desktop) mod region;
// No capture command is wired until platform display identity is verified.
#[cfg_attr(not(test), allow(dead_code))]
#[path = "whiteboard_handoff.rs"]
mod handoff;
#[path = "whiteboard_laser.rs"]
mod laser;
#[path = "whiteboard_toolbar.rs"]
mod toolbar;
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Board).as_ref() else {
        return 0;
    };
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, USER, 0);
        s.release(h);
        return 0;
    }
    let result = if msg == WM_INITDIALOG {
        s.initialize(h).map(|_| 1)
    } else {
        s.event(h, msg, wp, lp, s.now())
    };
    result.unwrap_or_else(|e| {
        s.error.set(Some(e));
        s.end(h);
        1
    })
}
// DLGTEMPLATE without background controls, fonts, border, or redirected GDI bitmap.
fn template() -> [u32; 6] {
    [
        WS_POPUP.0,
        (WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP).0,
        0,
        1 << 16,
        1,
        0,
    ]
}
pub(super) unsafe fn start(owner: HWND, state: &State) {
    if !super::capture_input::exclusive_available(state)
        || !super::tool_panel_availability::Availability::capture(state)
            .is_some_and(|a| a.allows(COMMAND))
    {
        return;
    }
    let Some(_modal) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    super::capture_countdown::cancel();
    let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
    let _ = (template, proc, Board::new);
    if let Err(e) = run_screen_whiteboard(owner, state) {
        crate::desktop::modal_message::show(
            Some(owner),
            &HSTRING::from(e.to_string()),
            &HSTRING::from(crate::ui_text::text("tray-whiteboard")),
            MB_OK | MB_ICONWARNING,
        );
    }
}

unsafe fn run_screen_whiteboard(owner: HWND, state: &State) -> Result<()> {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi).ok()?;
    let bounds = mi.rcMonitor;
    let session =
        super::overlay_board_window::OverlayWindowSession::spawn(owner, bounds, true, true, false)?;
    let mut msg = MSG::default();
    while !session.is_closed() && IsWindow(Some(owner)).as_bool() {
        let ret = GetMessageW(&mut msg, None, 0, 0).0;
        if ret < 0 {
            return Err(Error::from_win32());
        }
        if ret == 0 {
            PostQuitMessage(msg.wParam.0 as i32);
            break;
        }
        if msg.message == WM_KEYDOWN && msg.hwnd != session.canvas_hwnd() {
            let mut cls = [0u16; 16];
            let n = GetClassNameW(msg.hwnd, &mut cls) as usize;
            let is_edit = String::from_utf16_lossy(&cls[..n]).eq_ignore_ascii_case("edit");
            if !is_edit {
                let ctrl = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0;
                if session.dispatch_global_key(msg.wParam.0, ctrl) {
                    continue;
                }
            }
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let exported = session.take_save_pin_snapshot();
    drop(session);
    if let Some(snapshot) = exported {
        // Wait for the dismissed board to leave the composed screen before sampling.
        windows::Win32::Graphics::Dwm::DwmFlush()?;
        let w = (bounds.right - bounds.left).max(1);
        let h = (bounds.bottom - bounds.top).max(1);
        let tile = super::capture::region(bounds.left, bounds.top, w, h)?;
        let composed = super::display_composition::compose(
            &tile,
            &snapshot,
            &std::sync::atomic::AtomicBool::new(false),
        )?;
        super::open_job::start_pin(
            owner,
            state,
            composed,
            Some(POINT {
                x: bounds.left,
                y: bounds.top,
            }),
        )?;
    }
    Ok(())
}
#[cfg(test)]
#[path = "whiteboard_geometry.rs"]
mod geometry;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "whiteboard_overlay_tests.rs"]
mod tests;
