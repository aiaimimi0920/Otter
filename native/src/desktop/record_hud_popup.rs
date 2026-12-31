//! Modeless, capture-protected HUD flyout. An owned HWND cannot outlive the HUD;
//! no nested menu pump, global input hook or temporary camera session is required.
use super::{
    controls::webcam_menu::{self, Action as Camera},
    layout::*,
    *,
};
use otter_core::record_frame_presets::FramePreset;
use windows::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*},
};

#[path = "record_hud_popup_paint.rs"]
mod render;
#[path = "record_hud_popup_rows.rs"]
mod rows;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "record_hud_popup_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Dimensions,
    Output,
    Webcam,
    More,
}

impl Panel {
    pub(super) fn for_trigger(id: i32) -> Option<Self> {
        Some(match id {
            ID_DIM_READOUT => Self::Dimensions,
            ID_ACTIVE_READOUT => Self::Output,
            ID_WEBCAM_PIP => Self::Webcam,
            ID_MORE => Self::More,
            _ => return None,
        })
    }
    fn trigger(self) -> i32 {
        match self {
            Self::Dimensions => ID_DIM_READOUT,
            Self::Output => ID_ACTIVE_READOUT,
            Self::Webcam => ID_WEBCAM_PIP,
            Self::More => ID_MORE,
        }
    }
    fn allowed(self, s: &Hud) -> bool {
        !s.closing.get()
            && !s.flags.finish.load(Ordering::Acquire)
            && (self == Self::Webcam
                || (s.phase() == Phase::Ready && (self != Self::Dimensions || s.window.is_none())))
    }
    fn geometry(self) -> (i32, i32, i32) {
        match self {
            Self::Dimensions => (224, 32, 5),
            Self::Output => (268, 40, 2),
            Self::Webcam => (286, 40, 5),
            Self::More => (276, 40, 3),
        }
    }
    pub(super) fn bounds(self, trigger: RECT, work: RECT, below: bool, dpi: u32) -> RECT {
        let px = |d: i32| (d * dpi.max(96) as i32 + 48) / 96;
        let (width, step, rows) = self.geometry();
        let (w, h) = (px(width), px(step * rows));
        let x = match self {
            Self::Dimensions | Self::Output => trigger.left,
            Self::Webcam => trigger.left + (trigger.right - trigger.left - w) / 2,
            Self::More => trigger.right - w,
        };
        let y = if below {
            trigger.top - px(6) - h
        } else {
            trigger.bottom + px(6)
        };
        let left = x.clamp(work.left, (work.right - w).max(work.left));
        let top = y.clamp(work.top, (work.bottom - h).max(work.top));
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }
    unsafe fn anchor(self, h: HWND, s: &Hud) -> Result<RECT> {
        let mut rect = RECT::default();
        GetWindowRect(GetDlgItem(Some(h), self.trigger())?, &mut rect)?;
        Ok(self.bounds(
            rect,
            s.ui.work_area.get().unwrap_or(s.work),
            s.ui.docked_bottom.get(),
            windows::Win32::UI::HiDpi::GetDpiForWindow(h),
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Preset(FramePreset),
    Command(i32),
    Webcam(Camera),
}

#[derive(Default)]
pub(super) struct Popup {
    hwnd: Cell<HWND>,
    panel: Cell<Option<Panel>>,
    hot: Cell<Option<Action>>,
    pressed: Cell<Option<Action>>,
    model: RefCell<Vec<rows::Item>>,
}

impl Popup {
    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }
    pub(super) fn is_open(&self) -> bool {
        self.panel.get().is_some()
    }
    pub(super) fn matches(&self, id: i32) -> bool {
        self.panel.get().is_some_and(|p| p.trigger() == id)
    }
    fn hit(&self, lp: LPARAM) -> Option<Action> {
        let x = lp.0 as i16 as i32;
        let y = (lp.0 >> 16) as i16 as i32;
        self.model
            .borrow()
            .iter()
            .find(|item| {
                item.enabled
                    && item.rc.left <= x
                    && x < item.rc.right
                    && item.rc.top <= y
                    && y < item.rc.bottom
            })
            .map(|item| item.action)
    }
}

pub(super) unsafe fn refresh(s: &Hud) {
    let p = &s.ui.popup;
    if let Some(panel) = p.panel.get() {
        p.model.replace(rows::build(p.hwnd(), s, panel));
        let _ = InvalidateRect(Some(p.hwnd()), None, false);
    }
}

pub(super) unsafe fn reposition(h: HWND, s: &Hud) {
    let p = &s.ui.popup;
    let Some(panel) = p.panel.get() else {
        return;
    };
    if let Ok(r) = panel.anchor(h, s) {
        let _ = SetWindowPos(
            p.hwnd(),
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        );
        refresh(s);
    } else {
        close(s);
    }
}

unsafe fn detach(s: &Hud) {
    let p = &s.ui.popup;
    p.hwnd.set(HWND::default());
    p.panel.set(None);
    p.pressed.set(None);
    p.hot.set(None);
    p.model.borrow_mut().clear();
    s.ui.camera.dismiss();
    if let Some(h) = s.ui.hwnd.get() {
        controls::sync_excluded_hwnds(h, s);
        let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}

pub(super) unsafe fn close(s: &Hud) {
    let hwnd = s.ui.popup.hwnd();
    if !hwnd.is_invalid() {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        detach(s);
        let _ = DestroyWindow(hwnd);
    }
}

pub(super) unsafe fn toggle(h: HWND, s: &Hud, panel: Panel) {
    let same = s.ui.popup.panel.get() == Some(panel);
    close(s);
    if same || !panel.allowed(s) {
        return;
    }
    if let Err(error) = open(h, s, panel) {
        // An optional panel is never allowed to abort a live recording.
        close(s);
        eprintln!("native-record-hud-menu: {error}");
    }
}

unsafe fn open(h: HWND, s: &Hud, panel: Panel) -> Result<()> {
    hints::protected(h)?;
    let r = panel.anchor(h, s)?;
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let class = w!("Otter.Record.HudFlyout");
    static REGISTER: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    REGISTER.get_or_init(|| {
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        });
    });
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class,
        None,
        WS_POPUP,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        Some(h),
        None,
        Some(instance),
        None,
    )?;
    let p = &s.ui.popup;
    p.hwnd.set(hwnd);
    p.panel.set(Some(panel));
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, s as *const _ as isize);
    theme::exclude_from_capture(hwnd)?;
    appearance::attach(hwnd)?;
    modal_shell::apply_dark_frame(hwnd);
    controls::sync_excluded_hwnds(h, s);
    refresh(s);
    let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    if IsWindowVisible(h).as_bool() {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(())
}

unsafe fn invoke(s: &Hud, action: Action) -> Result<()> {
    let Some(h) = s.ui.hwnd.get() else {
        return Ok(());
    };
    let p = &s.ui.popup;
    if !p.panel.get().is_some_and(|panel| panel.allowed(s))
        || !p
            .model
            .borrow()
            .iter()
            .any(|item| item.enabled && item.action == action)
    {
        return Ok(());
    }
    match action {
        Action::Preset(preset) => {
            close(s);
            if s.fullscreen() {
                command(h, s, ID_REGION as usize)?;
            }
            s.ui.explicit_region.set(true);
            if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                fo.apply_preset(preset);
            }
        }
        Action::Command(id) => command(h, s, id as usize)?,
        Action::Webcam(action) => webcam_menu::apply(h, s, action)?,
    }
    refresh(s);
    Ok(())
}

unsafe fn activate(s: &Hud, action: Option<Action>) {
    if let Some(action) = action {
        if let Err(error) = invoke(s, action) {
            close(s);
            eprintln!("native-record-hud-option: {error}");
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(s) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Hud).as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let p = &s.ui.popup;
    match msg {
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if p.hwnd() == hwnd {
                detach(s);
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            render::paint(hwnd, BeginPaint(hwnd, &mut ps), s);
            let _ = EndPaint(hwnd, &ps);
        }
        WM_PRINTCLIENT if wp.0 != 0 => render::paint(hwnd, HDC(wp.0 as _), s),
        WM_DPICHANGED => refresh(s),
        WM_ACTIVATE
            if wp.0 & 0xffff == WA_INACTIVE as usize
                && s.ui.hwnd.get() != Some(HWND(lp.0 as _)) =>
        {
            close(s)
        }
        WM_CLOSE | WM_CANCELMODE => close(s),
        WM_MOUSEMOVE => {
            let hit = p.hit(lp);
            if p.hot.replace(hit) != hit {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        WM_MOUSELEAVE => {
            p.hot.set(None);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            if GetCapture() == hwnd {
                p.pressed.set(p.hit(lp));
            }
        }
        WM_CAPTURECHANGED => p.pressed.set(None),
        WM_LBUTTONUP if GetCapture() == hwnd => {
            let hit = p.pressed.take();
            let _ = ReleaseCapture();
            if hit == p.hit(lp) {
                activate(s, hit);
            }
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wp.0 as u16);
            match key {
                VK_ESCAPE => close(s),
                VK_RETURN | VK_SPACE => activate(s, p.hot.get()),
                VK_UP | VK_LEFT | VK_DOWN | VK_RIGHT | VK_TAB => {
                    let choices: Vec<_> = p
                        .model
                        .borrow()
                        .iter()
                        .filter(|item| item.enabled)
                        .map(|item| item.action)
                        .collect();
                    let n = choices.len();
                    if n > 0 {
                        let back = matches!(key, VK_UP | VK_LEFT)
                            || (key == VK_TAB && GetKeyState(VK_SHIFT.0 as i32) < 0);
                        let i = choices.iter().position(|a| Some(*a) == p.hot.get());
                        let next = if back {
                            (i.unwrap_or(0) + n - 1) % n
                        } else {
                            i.map_or(0, |i| (i + 1) % n)
                        };
                        p.hot.set(Some(choices[next]));
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}
