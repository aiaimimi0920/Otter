//! Lifetime and Win32 routing for the tutorial editor. Never hold REVIEW across modal or EDIT calls.
use super::{image::Image, sop_review_export as export, sop_review_icons::ReviewAction as Action};
use crate::ui_text::text;
use otter_core::{
    pin_interaction_policy::PinInteractionPolicy,
    sop_document::{SopDocument, SopRect, SopStep},
    wave3_prefs::StepCropMode,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

#[path = "sop_review_fields.rs"]
mod fields;
#[path = "sop_review_input.rs"]
mod input;
#[path = "sop_review_jobs.rs"]
mod jobs;
#[path = "sop_review_layout.rs"]
mod layout;
#[path = "sop_review_model.rs"]
mod model;
#[path = "sop_review_paint.rs"]
mod paint;
#[path = "sop_review_preview.rs"]
mod preview;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "sop_review_tests.rs"]
mod tests;
use layout::{Layout, Pos};

pub(super) const CLASS_NAME: PCWSTR = w!("Otter.Native.SopReviewWindow");
const TIMER: usize = 79;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Button(Action),
    Row(usize),
    Arrow(usize, Action),
    Thumb,
    Stage,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    List,
    Button(Action),
    Field(usize),
}
#[derive(Clone, Copy)]
struct Press {
    hit: Hit,
    start: Pos,
    end: Pos,
    offset: f32,
    panning: bool,
}

struct ReviewState {
    hwnd: HWND,
    edits: [HWND; 3],
    field_step: Option<u64>,
    font: HFONT,
    layout: Layout,
    inspection: layout::Inspection,
    doc: SopDocument,
    temp_dir: PathBuf,
    policy: Rc<Cell<PinInteractionPolicy>>,
    selected: usize,
    scroll: f32,
    history: model::History,
    focus: Focus,
    hover: Option<Hit>,
    press: Option<Press>,
    mask: bool,
    status: Option<&'static str>,
    pending_pin: Option<Image>,
    preview: preview::Previews,
    painter: Option<paint::Painter>,
    work: Option<jobs::Work>,
    modal: bool,
    timer: bool,
}

impl ReviewState {
    fn busy(&self) -> bool {
        self.work.is_some() || self.modal
    }
    fn stage_image(&self) -> Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F> {
        let img = self.preview.current()?;
        Some(
            self.inspection
                .image(layout::inset(self.layout.stage, 8.), img.width, img.height),
        )
    }
    fn inspect(&mut self, at: Pos, steps: f32, delta: Pos) {
        if let Some(dst) = self.stage_image() {
            self.inspection
                .adjust(layout::inset(self.layout.stage, 8.), dst, at, steps, delta);
        }
    }
}
impl Drop for ReviewState {
    fn drop(&mut self) {
        self.work.take();
        drop(std::mem::take(&mut self.preview));
        if !self.font.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.font.into());
            }
        }
        if let Err(e) = std::fs::remove_dir_all(&self.temp_dir) {
            eprintln!("native-sop-review-cleanup: {:?}", e.kind());
        }
    }
}
thread_local! {
    static REVIEW:RefCell<Option<ReviewState>>=const{RefCell::new(None)};
    static SYNCING:Cell<bool>=const{Cell::new(false)};
    static REGISTERED:Cell<bool>=const{Cell::new(false)};
}
fn read<T>(f: impl FnOnce(&ReviewState) -> T) -> Option<T> {
    REVIEW.with_borrow(|s| s.as_ref().map(f))
}
fn update<T>(f: impl FnOnce(&mut ReviewState) -> T) -> Option<T> {
    REVIEW.with_borrow_mut(|s| s.as_mut().map(f))
}
pub(super) fn occupied() -> bool {
    REVIEW.with_borrow(Option::is_some)
}
pub(super) fn session_end_ready() -> bool {
    read(|s| !s.busy() && s.history.exported).unwrap_or(true)
}
pub(super) fn take_pending_pin() -> Option<Image> {
    update(|s| s.pending_pin.take()).flatten()
}
pub(super) unsafe fn pin_result(ok: bool) {
    if let Some(hwnd) = update(|s| {
        s.status = Some(if ok {
            "sop-review-pin-ready"
        } else {
            "sop-review-pin-failed"
        });
        s.hwnd
    }) {
        redraw(hwnd);
    }
}
unsafe fn redraw(hwnd: HWND) {
    let _ = InvalidateRect(Some(hwnd), None, false);
}
pub(super) unsafe fn refresh_language() {
    if let Some(hwnd) = read(|s| s.hwnd) {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(text("sop-review-title")));
        redraw(hwnd);
    }
}
pub(super) unsafe fn activate() -> bool {
    let Some(hwnd) = read(|s| s.hwnd) else {
        return false;
    };
    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    let _ = SetForegroundWindow(hwnd);
    true
}
pub(super) unsafe fn translate(msg: &MSG) -> bool {
    input::translate(msg)
}
#[cfg(test)]
pub(super) unsafe fn open(doc: SopDocument, temp_dir: PathBuf) -> Option<HWND> {
    open_with_policy(doc, temp_dir, Default::default())
}

unsafe fn placement() -> (i32, i32, i32, i32) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return (CW_USEDEFAULT, CW_USEDEFAULT, 1120, 760);
    }
    let (mut dpi, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
    let r = info.rcWork;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let width = (1120 * dpi as i32 / 96).min(w);
    let height = (760 * dpi as i32 / 96).min(h);
    (
        r.left + (w - width) / 2,
        r.top + (h - height) / 2,
        width,
        height,
    )
}
pub(super) unsafe fn open_with_policy(
    doc: SopDocument,
    temp_dir: PathBuf,
    policy: Rc<Cell<PinInteractionPolicy>>,
) -> Option<HWND> {
    if activate() {
        return None;
    }
    let instance = HINSTANCE(GetModuleHandleW(None).ok()?.0);
    if !REGISTERED.get() {
        let atom = RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            lpfnWndProc: Some(wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            ..Default::default()
        });
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return None;
        }
        REGISTERED.set(true);
    }
    let (x, y, w, h) = placement();
    let hwnd = CreateWindowExW(
        WS_EX_APPWINDOW,
        CLASS_NAME,
        &HSTRING::from(text("sop-review-title")),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(instance),
        None,
    )
    .ok()?;
    crate::desktop::modal_shell::apply_dark_frame(hwnd);
    let Ok(edits) = fields::create(hwnd, instance) else {
        let _ = DestroyWindow(hwnd);
        return None;
    };
    REVIEW.with_borrow_mut(|r| {
        *r = Some(ReviewState {
            hwnd,
            edits,
            field_step: None,
            font: HFONT::default(),
            doc,
            temp_dir,
            policy,
            layout: Layout::new(w, h, 96),
            inspection: Default::default(),
            selected: 0,
            scroll: 0.,
            history: Default::default(),
            focus: Focus::List,
            hover: None,
            press: None,
            mask: false,
            status: None,
            pending_pin: None,
            preview: Default::default(),
            painter: None,
            work: None,
            modal: false,
            timer: false,
        })
    });
    fields::resize(hwnd);
    fields::sync(true);
    let _ = ShowWindow(hwnd, SW_SHOW);
    Some(hwnd)
}
/// Explicit exit (including installing an update) must not discard an unexported guide.
pub(super) unsafe fn allow_exit() -> bool {
    let Some((hwnd, busy, saved)) = read(|s| (s.hwnd, s.busy(), s.history.exported)) else {
        return true;
    };
    if busy {
        activate();
        return false;
    }
    saved || confirm(hwnd, "sop-review-close-confirm")
}
pub(super) fn shutdown() {
    if let Some(hwnd) = read(|s| s.hwnd) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe fn confirm(hwnd: HWND, key: &'static str) -> bool {
    if update(|s| std::mem::replace(&mut s.modal, true)) != Some(false) {
        return false;
    }
    let answer = crate::desktop::modal_message::show(
        Some(hwnd),
        text(key),
        text("sop-review-title"),
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    );
    update(|s| {
        s.modal = false;
        s.hwnd == hwnd
    }) == Some(true)
        && answer == IDYES
}
unsafe fn close(hwnd: HWND) {
    if read(|s| s.modal) != Some(false) {
        return;
    }
    if read(|s| s.work.is_some()) == Some(true) {
        jobs::cancel(hwnd);
        return;
    }
    if read(|s| s.history.exported) == Some(true) || confirm(hwnd, "sop-review-close-confirm") {
        let _ = DestroyWindow(hwnd);
    }
}
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO if lp.0 != 0 => {
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
            m.ptMinTrackSize = POINT {
                x: ((layout::MIN_W + 16.) * scale) as i32,
                y: ((layout::MIN_H + 39.) * scale) as i32,
            };
        }
        WM_DPICHANGED if lp.0 != 0 => {
            let r = *(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            fields::resize(hwnd);
        }
        WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => fields::resize(hwnd),
        WM_COMMAND => fields::command(hwnd, wp, lp),
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => return fields::colors(wp),
        WM_SETFOCUS | WM_KILLFOCUS => redraw(hwnd),
        WM_TIMER if wp.0 == TIMER => jobs::tick(hwnd),
        WM_MOUSEWHEEL | WM_MOUSELEAVE | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP
        | WM_CAPTURECHANGED | WM_CANCELMODE => input::pointer(hwnd, msg, wp, lp),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            paint::paint(hwnd, dc);
            let _ = EndPaint(hwnd, &ps);
        }
        WM_PRINT
            if lp.0 as i32 & (PRF_CLIENT | PRF_CHILDREN | PRF_NONCLIENT)
                == (PRF_CLIENT | PRF_CHILDREN) =>
        {
            let dc = HDC(wp.0 as *mut _);
            paint::paint(hwnd, dc);
            fields::print_client(hwnd, dc);
        }
        WM_PRINTCLIENT => paint::paint(hwnd, HDC(wp.0 as *mut _)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE => close(hwnd),
        WM_NCDESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER);
            if read(|s| s.hwnd) == Some(hwnd) {
                drop(REVIEW.with_borrow_mut(Option::take));
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}
