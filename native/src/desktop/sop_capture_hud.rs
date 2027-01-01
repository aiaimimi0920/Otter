//! Non-activating, capture-excluded tutorial strip. One live HWND and surface per UI thread.
use super::sop_capture_icons::HudButton;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_core::wave3_prefs::{StepCaptureScope, StepCropMode};
use std::cell::{Cell, RefCell};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[path = "sop_capture_hud_paint.rs"]
mod paint;
#[path = "sop_capture_hud_state.rs"]
mod state;
pub(super) use state::{HudSnapshot, Notice, Phase};

pub(super) const CLASS_NAME: windows::core::PCWSTR = w!("Otter.Native.SopCaptureHud");
const WIDTH_DIP: i32 = 640;
const MIN_DIP: i32 = 460;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    width: i32,
    dpi: u32,
}
impl Layout {
    fn new(work_width: i32, dpi: u32) -> Self {
        // Prefer the monitor scale; fit even a portrait display or unusually large accessibility scale.
        let width96 = work_width.max(1).saturating_mul(96);
        let dpi = dpi.clamp(96, 768).min((width96 / MIN_DIP).max(1) as u32);
        Self {
            width: (width96 / dpi as i32).clamp(MIN_DIP, WIDTH_DIP),
            dpi,
        }
    }
    fn compact(self) -> bool {
        self.width < 480
    }
    fn height(self) -> i32 {
        if self.compact() {
            90
        } else {
            68
        }
    }
    fn pixels(self) -> SIZE {
        let px = |v: i32| (v * self.dpi as i32 + 48) / 96;
        SIZE {
            cx: px(self.width),
            cy: px(self.height()),
        }
    }
    fn button(self, index: usize) -> D2D_RECT_F {
        let gap = if self.compact() { 4.0 } else { 6.0 };
        let extra = if self.compact() { 16. } else { 18. };
        let pitch = (self.width as f32 - 16.0 + gap - extra) / HudButton::ALL.len() as f32;
        let left = 8.0 + index as f32 * pitch + if index > 2 { extra } else { 0. };
        let bottom = self.height() as f32 - 8.0;
        D2D_RECT_F {
            left,
            top: bottom - 30.0,
            right: left + pitch - gap + if index == 2 { extra } else { 0. },
            bottom,
        }
    }
    fn hit(self, point: POINT) -> Option<HudButton> {
        let x = point.x as f32 * 96.0 / self.dpi as f32;
        let y = point.y as f32 * 96.0 / self.dpi as f32;
        HudButton::ALL
            .into_iter()
            .enumerate()
            .find_map(|(index, btn)| {
                let r = self.button(index);
                ((r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)).then_some(btn)
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudAction {
    Button(HudButton),
    Close,
    DisplayChanged,
}
pub(super) struct HudWindow {
    pub hwnd: HWND,
    pub state: HudSnapshot,
}

thread_local! {
    static ACTIVE: Cell<Option<HWND>> = const {Cell::new(None)};
    static PENDING: Cell<Option<HudAction>> = const {Cell::new(None)};
    static LIVE: Cell<HudSnapshot> = Cell::new(HudSnapshot::default());
    static LAYOUT: Cell<Layout> = const {Cell::new(Layout {width: WIDTH_DIP, dpi:96})};
    static SURFACE: RefCell<Option<paint::Surface>> = const {RefCell::new(None)};
    static DRAG: Cell<Option<POINT>> = const {Cell::new(None)};
    static FAILED: Cell<bool> = const {Cell::new(false)};
    static RELOCATING: Cell<bool> = const {Cell::new(false)};
}

unsafe fn monitor(anchor: POINT) -> Result<(RECT, Layout)> {
    let mon = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(mon, &mut info).ok()?;
    let mut dx = 96;
    let mut dy = 96;
    GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)?;
    let work = info.rcWork;
    Ok((work, Layout::new(work.right - work.left, dx)))
}
fn clamp(work: RECT, size: SIZE, pos: POINT) -> POINT {
    POINT {
        x: pos
            .x
            .clamp(work.left, (work.right - size.cx).max(work.left)),
        y: pos.y.clamp(work.top, (work.bottom - size.cy).max(work.top)),
    }
}
fn dock(work: RECT, layout: Layout) -> POINT {
    let s = layout.pixels();
    clamp(
        work,
        s,
        POINT {
            x: work.left.midpoint(work.right) - s.cx / 2,
            y: work.bottom - s.cy - 24 * layout.dpi as i32 / 96,
        },
    )
}

pub(super) unsafe fn create_hud(
    scope: StepCaptureScope,
    crop_mode: StepCropMode,
) -> Result<HudWindow> {
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let atom = RegisterClassW(&WNDCLASSW {
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        lpfnWndProc: Some(wnd_proc),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    });
    if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return Err(Error::from_win32());
    }
    let mut anchor = POINT::default();
    // A private/non-input desktop may deny cursor reads; its nearest work area is still usable.
    let _ = GetCursorPos(&mut anchor);
    let (work, layout) = monitor(anchor)?;
    let pos = dock(work, layout);
    let size = layout.pixels();
    let initial = HudSnapshot {
        scope,
        crop_mode,
        unavailable: Some(Notice::Warmup),
        ..Default::default()
    };
    LIVE.set(initial);
    PENDING.set(None);
    FAILED.set(false);
    DRAG.set(None);
    LAYOUT.set(layout);
    let hwnd = CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
        CLASS_NAME,
        w!(""),
        WS_POPUP,
        pos.x,
        pos.y,
        size.cx,
        size.cy,
        None,
        None,
        Some(instance),
        None,
    )?;
    let mut hud = HudWindow {
        hwnd,
        state: initial,
    };
    let init = || -> Result<()> {
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        GetWindowDisplayAffinity(hwnd, &mut affinity)?;
        if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
            return Err(Error::from(E_FAIL));
        }
        paint(hwnd)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if !available(hwnd) {
            return Err(Error::from(E_FAIL));
        }
        Ok(())
    };
    if let Err(e) = init() {
        destroy_hud(&mut hud);
        return Err(e);
    }
    ACTIVE.set(Some(hwnd));
    super::strip_theme::register_refresh(refresh_theme);
    Ok(hud)
}

// Layered windows have no WM_PAINT path. Re-present the same snapshot without touching
// capture, drag state or pending actions when the committed appearance changes.
pub(super) fn refresh_theme() {
    if let Some(hwnd) = ACTIVE.get() {
        unsafe { repaint(hwnd) };
    }
}

pub(super) unsafe fn available(hwnd: HWND) -> bool {
    !FAILED.get() && IsWindowVisible(hwnd).as_bool()
}
pub(super) fn take_action() -> Option<HudAction> {
    PENDING.take()
}
pub(super) unsafe fn sync_hud(hud: &HudWindow) {
    let live = LIVE.get();
    LIVE.set(HudSnapshot {
        hover: live.hover,
        pressed: live.pressed.filter(|_| live.phase == hud.state.phase),
        ..hud.state
    });
    repaint(hud.hwnd);
}
pub(super) fn destroy_hud(hud: &mut HudWindow) {
    unsafe {
        if !hud.hwnd.is_invalid() && IsWindow(Some(hud.hwnd)).as_bool() {
            let _ = DestroyWindow(hud.hwnd);
        }
    }
    hud.hwnd = HWND::default();
    SURFACE.take();
    PENDING.set(None);
    DRAG.set(None);
}

unsafe fn paint(hwnd: HWND) -> Result<()> {
    let layout = LAYOUT.get();
    // Do not hold a RefCell borrow across an HWND call, including during a monitor change.
    let surface = match SURFACE.take() {
        Some(surface) if surface.layout == layout => surface,
        _ => paint::Surface::new(layout)?,
    };
    surface.present(hwnd, LIVE.get())?;
    SURFACE.set(Some(surface));
    Ok(())
}
unsafe fn repaint(hwnd: HWND) {
    if !FAILED.get() && paint(hwnd).is_err() {
        FAILED.set(true);
    }
}
unsafe fn relocate(hwnd: HWND, anchor: POINT, pos: Option<POINT>) -> Result<()> {
    let (work, layout) = monitor(anchor)?;
    let size = layout.pixels();
    let pos = clamp(work, size, pos.unwrap_or_else(|| dock(work, layout)));
    let old = LAYOUT.replace(layout);
    RELOCATING.set(true);
    let moved = SetWindowPos(
        hwnd,
        None,
        pos.x,
        pos.y,
        size.cx,
        size.cy,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    RELOCATING.set(false);
    moved?;
    if old != layout {
        paint(hwnd)?;
    }
    Ok(())
}
pub(super) unsafe fn show_after_selection(hwnd: HWND, anchor: Option<POINT>) {
    if anchor.is_some_and(|anchor| relocate(hwnd, anchor, None).is_err()) {
        FAILED.set(true);
    }
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
}

unsafe fn update_pointer(hwnd: HWND, hover: Option<HudButton>, pressed: Option<HudButton>) {
    let mut state = LIVE.get();
    if state.hover != hover || state.pressed != pressed {
        state.hover = hover;
        state.pressed = pressed;
        LIVE.set(state);
        repaint(hwnd);
    }
}
unsafe fn clear_capture(hwnd: HWND) {
    DRAG.set(None);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
}
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let local = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if let Some(offset) = DRAG.get() {
                let mut cur = POINT::default();
                if GetCursorPos(&mut cur).is_ok() {
                    let dpi = LAYOUT.get().dpi as i32;
                    let pos = POINT {
                        x: cur.x - offset.x * dpi / 96,
                        y: cur.y - offset.y * dpi / 96,
                    };
                    if relocate(hwnd, cur, Some(pos)).is_err() {
                        FAILED.set(true);
                    }
                }
            } else {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    hwndTrack: hwnd,
                    dwFlags: TME_LEAVE,
                    ..Default::default()
                });
                update_pointer(hwnd, LAYOUT.get().hit(local), LIVE.get().pressed);
            }
        }
        WM_MOUSELEAVE => update_pointer(hwnd, None, LIVE.get().pressed),
        WM_LBUTTONDOWN => {
            let layout = LAYOUT.get();
            if let Some(btn) = layout.hit(local) {
                if LIVE.get().enabled(btn) {
                    SetCapture(hwnd);
                    update_pointer(hwnd, Some(btn), Some(btn));
                }
            } else if local.y * 96 < (layout.height() - 38) * layout.dpi as i32 {
                DRAG.set(Some(POINT {
                    x: local.x * 96 / layout.dpi as i32,
                    y: local.y * 96 / layout.dpi as i32,
                }));
                SetCapture(hwnd);
            }
        }
        WM_LBUTTONUP => {
            let hit = LAYOUT.get().hit(local);
            let state = LIVE.get();
            if let Some(btn) = hit.filter(|&b| state.pressed == Some(b) && state.enabled(b)) {
                if PENDING.get().is_none() {
                    PENDING.set(Some(HudAction::Button(btn)));
                }
            }
            clear_capture(hwnd);
            update_pointer(hwnd, hit, None);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            clear_capture(hwnd);
            update_pointer(hwnd, None, None);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE if !RELOCATING.get() => {
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_ok() {
                let anchor = POINT {
                    x: rc.left.midpoint(rc.right),
                    y: rc.top.midpoint(rc.bottom),
                };
                if relocate(
                    hwnd,
                    anchor,
                    Some(POINT {
                        x: rc.left,
                        y: rc.top,
                    }),
                )
                .is_err()
                {
                    FAILED.set(true);
                }
            }
            if msg == WM_DISPLAYCHANGE {
                PENDING.set(Some(HudAction::DisplayChanged));
            }
        }
        WM_CLOSE => PENDING.set(Some(HudAction::Close)),
        WM_NCDESTROY => {
            if ACTIVE.get() == Some(hwnd) {
                ACTIVE.set(None);
            }
            FAILED.set(true);
            DRAG.set(None);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "sop_capture_hud_tests.rs"]
pub(super) mod tests;
