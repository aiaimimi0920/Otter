//! Layered HWND host (`Otter.Native.SilentToast`), `MA_NOACTIVATE` pointer/timer routing, and owner lifecycle teardown.
use super::super::silent_capture_job::{self, Ticket};
use super::super::State;
use super::{hide_and_clear, paint_current, pin_staged, Action, PIN_REQUEST, TOAST};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Graphics::Gdi::{PtInRect, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

const CLASS_NAME: PCWSTR = w!("Otter.Native.SilentToast");
const NON_RUDE: PCWSTR = w!("NonRudeHWND");
const TIMER: usize = 0x4F60;

fn lparam_point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

pub(super) unsafe fn ensure_window() -> Result<HWND> {
    create_or_reuse(|hwnd| {
        let mut affinity = 0;
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        GetWindowDisplayAffinity(hwnd, &mut affinity)?;
        Ok(affinity == WDA_EXCLUDEFROMCAPTURE.0)
    })
}

unsafe fn create_or_reuse(protect: impl FnOnce(HWND) -> Result<bool>) -> Result<HWND> {
    let hwnd = TOAST.with_borrow(|c| c.hwnd);
    if IsWindow(Some(hwnd)).as_bool() {
        return Ok(hwnd);
    }
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();
    let mut info = WNDCLASSW::default();
    if GetClassInfoW(Some(instance), CLASS_NAME, &mut info).is_err() {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_win32());
        }
    }
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        CLASS_NAME,
        w!(""),
        WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        Some(instance),
        None,
    )?;
    if let Err(error) = SetPropW(hwnd, NON_RUDE, Some(HANDLE(1usize as *mut _))) {
        let _ = DestroyWindow(hwnd);
        return Err(error);
    }
    // Result feedback can degrade; capture and recording surfaces cannot.
    if !matches!(protect(hwnd), Ok(true)) {
        eprintln!("native-silent-toast: capture exclusion unavailable");
    }
    TOAST.with_borrow_mut(|c| c.hwnd = hwnd);
    Ok(hwnd)
}

pub(super) unsafe fn start_timer(hwnd: HWND) -> Result<()> {
    if SetTimer(Some(hwnd), TIMER, 33, None) == 0 {
        return Err(Error::from_win32());
    }
    Ok(())
}

pub(super) unsafe fn hide_window(hwnd: HWND) {
    if !hwnd.is_invalid() && IsWindow(Some(hwnd)).as_bool() {
        let _ = KillTimer(Some(hwnd), TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

const LOOM_REQUEST: u32 = WM_APP + 0x672;

pub(in crate::desktop) unsafe fn dispatch(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> bool {
    if msg == LOOM_REQUEST {
        if Ticket(wp.0).current() {
            use crate::desktop::device_authorization_ui as loom;
            if let Err(error) = loom::execute(hwnd, state, loom::SELECT) {
                eprintln!("native-loom-settings: {error}");
            }
        }
        return true;
    }
    if msg == PIN_REQUEST {
        if Ticket(wp.0).current() {
            pin_staged(hwnd, state);
        }
        return true;
    }
    if msg == WM_DESTROY {
        super::super::silent_ocr_job::retire(Some(hwnd));
        super::super::silent_quick_save::retire(Some(hwnd));
        if TOAST.with_borrow(|c| c.owner == hwnd) {
            hide_and_clear(true);
        }
    }
    false
}

pub(super) unsafe fn on_timer(hwnd: HWND) {
    let mut rc = RECT::default();
    let hovered = GetWindowRect(hwnd, &mut rc).is_ok() && PtInRect(&rc, cursor()).as_bool();
    on_timer_with_hover(hwnd, hovered);
}

pub(in crate::desktop) fn cursor() -> POINT {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    pt
}

pub(in crate::desktop) unsafe fn report_capture_failure(hwnd: HWND, error: &Error) {
    eprintln!("native-silent-capture: {error}");
    if IsWindow(Some(hwnd)).as_bool() {
        silent_capture_job::supersede();
        let _ = super::show(
            hwnd,
            Some(cursor()),
            super::Tone::Warning,
            crate::ui_text::format1("capture-failed", "error", error.to_string()),
            "",
            Action::None,
            Some(3200),
        );
    }
}

pub(super) unsafe fn on_timer_with_hover(hwnd: HWND, hovered: bool) {
    let (need_paint, expired) = TOAST.with_borrow_mut(|c| c.step_timer(hovered));
    if expired {
        hide_and_clear(true);
    } else if need_paint {
        let _ = paint_current(hwnd);
    }
}

unsafe fn on_click(pt: POINT) {
    let (owner, hit, keep) = TOAST.with_borrow(|c| {
        (
            c.owner,
            c.hits_action(pt),
            matches!(c.action, Action::ToPin),
        )
    });
    if !hit {
        silent_capture_job::supersede();
        return;
    }
    let ticket = Ticket::get();
    let (_, action) = hide_and_clear(!keep);
    if !ticket.current() {
        return;
    }
    match action {
        Action::ToPin
            if !IsWindow(Some(owner)).as_bool()
                || PostMessageW(Some(owner), PIN_REQUEST, WPARAM(ticket.0), LPARAM(0)).is_err() =>
        {
            TOAST.with_borrow_mut(|c| c.staged = None);
        }
        Action::LoomSettings if IsWindow(Some(owner)).as_bool() => {
            if let Err(error) = PostMessageW(Some(owner), LOOM_REQUEST, WPARAM(ticket.0), LPARAM(0))
            {
                eprintln!("native-loom-request: {error}");
            }
        }
        Action::LocateExport(path) => {
            if super::super::silent_quick_save::reveal_export(&path).is_err() {
                let _ = super::show(
                    owner,
                    Some(cursor()),
                    super::Tone::Warning,
                    crate::ui_text::text("pin-export-missing"),
                    "",
                    Action::None,
                    Some(3200),
                );
            }
        }
        Action::Locate(path) => {
            if let Err(error) = super::super::silent_quick_save::reveal_saved_file(&path) {
                eprintln!("native-silent-locate: {error}");
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            let over = GetCursorPos(&mut pt).is_ok()
                && ScreenToClient(hwnd, &mut pt).as_bool()
                && TOAST.with_borrow(|c| c.hits_action(pt));
            if let Ok(cur) = LoadCursorW(None, if over { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(Some(cur));
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let pt = lparam_point(lp);
            let changed = TOAST.with_borrow_mut(|c| c.hover(c.hits_action(pt)));
            if changed {
                let _ = paint_current(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            on_click(lparam_point(lp));
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER => {
            on_timer(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, NON_RUDE);
            let _ = KillTimer(Some(hwnd), TIMER);
            TOAST.with_borrow_mut(|c| {
                if c.hwnd == hwnd {
                    *c = Default::default();
                }
            });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn receipt_survives_affinity_failure() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        for result in [Err(Error::from(E_FAIL)), Ok(false)] {
            let hwnd = create_or_reuse(|_| result).unwrap();
            super::show(
                HWND::default(),
                Some(POINT { x: 100, y: 100 }),
                super::Tone::Success,
                "ok",
                "",
                Action::ToPin,
                Some(3200),
            )
            .unwrap();
            assert!(IsWindowVisible(hwnd).as_bool());
            assert_eq!(
                SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None),
                LRESULT(MA_NOACTIVATE as isize)
            );
            super::shutdown();
        }
    });
}
