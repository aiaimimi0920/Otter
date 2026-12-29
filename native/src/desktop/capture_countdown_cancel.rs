//! Only the close target accepts input. The badge and four borders remain click-through.
use super::*;
use crate::desktop::{modal_shell::bgr, strip_theme};
use windows::Win32::UI::{
    Controls::{TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW},
    Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};

pub(super) struct Button {
    // Drop the subclassing tooltip before its owner and the borrowed text.
    _tip: Window,
    pub(super) window: Window,
    _hint: HSTRING,
}

pub(super) unsafe fn create(x: i32, y: i32, size: i32) -> Result<Button> {
    let hint = HSTRING::from(crate::ui_text::text("capture-countdown-cancel"));
    let window = Window(CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        w!("BUTTON"),
        &hint,
        WS_POPUP,
        x,
        y,
        size,
        size,
        None,
        None,
        None,
        None,
    )?);
    let hwnd = window.0;
    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
    SetLayeredWindowAttributes(hwnd, COLORREF(0), 242, LWA_ALPHA)?;
    SetWindowSubclass(hwnd, Some(procedure), BADGE_SUBCLASS, 0).ok()?;
    SetPropW(hwnd, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
    let tip = Window(CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        w!("tooltips_class32"),
        None,
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(hwnd),
        None,
        None,
        None,
    )?);
    SetWindowDisplayAffinity(tip.0, WDA_EXCLUDEFROMCAPTURE)?;
    let info = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        hwnd,
        uFlags: TTF_SUBCLASS,
        uId: 1,
        rect: RECT {
            right: size,
            bottom: size,
            ..Default::default()
        },
        lpszText: windows::core::PWSTR(hint.as_ptr() as *mut _),
        ..Default::default()
    };
    if SendMessageW(
        tip.0,
        TTM_ADDTOOLW,
        None,
        Some(LPARAM(&info as *const _ as isize)),
    )
    .0 == 0
    {
        return Err(Error::new(E_FAIL, "Could not add delayed capture tooltip"));
    }
    SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        x,
        y,
        size,
        size,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )?;
    Ok(Button {
        _tip: tip,
        window,
        _hint: hint,
    })
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    if !dc.is_invalid() {
        let colors = strip_theme::current().colors();
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(
            dc,
            bgr(if GetCapture() == hwnd {
                colors.down
            } else {
                colors.control
            }),
        );
        FillRect(dc, &r, brush);
        SetDCBrushColor(dc, bgr(colors.edge));
        FrameRect(dc, &r, brush);
        let arm = (r.right / 6).max(1);
        let center = r.right / 2;
        let pen = CreatePen(PS_SOLID, (r.right / 15).max(1), bgr(colors.text));
        if !pen.is_invalid() {
            let old = SelectObject(dc, pen.into());
            for sign in [-1, 1] {
                let _ = MoveToEx(dc, center - arm, center + sign * arm, None);
                let _ = LineTo(dc, center + arm, center - sign * arm);
            }
            SelectObject(dc, old);
            let _ = DeleteObject(pen.into());
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
                SetCursor(Some(hand));
                return LRESULT(1);
            }
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint(hwnd),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_CAPTURECHANGED => {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_CANCELMODE if GetCapture() == hwnd => {
            let _ = ReleaseCapture();
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            let mut r = RECT::default();
            let inside = GetClientRect(hwnd, &mut r).is_ok()
                && (0..r.right).contains(&(lp.0 as i16 as i32))
                && (0..r.bottom).contains(&((lp.0 >> 16) as i16 as i32));
            let _ = ReleaseCapture();
            // ReleaseCapture can re-enter; never cancel a replacement countdown.
            if inside
                && ACTIVE
                    .with_borrow(|slot| slot.as_ref().is_some_and(|p| p.close.window.0 == hwnd))
            {
                cancel();
            }
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, w!("NonRudeHWND"));
            let _ = RemoveWindowSubclass(hwnd, Some(procedure), id);
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => return DefSubclassProc(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) unsafe fn verify_click() {
    use windows::Win32::UI::Controls::TTM_GETTOOLCOUNT;
    let (button, tip) = ACTIVE.with_borrow(|p| {
        let close = &p.as_ref().unwrap().close;
        (close.window.0, close._tip.0)
    });
    assert_eq!(SendMessageW(tip, TTM_GETTOOLCOUNT, None, None).0, 1);
    for w in [button, tip] {
        let mut affinity = 0;
        GetWindowDisplayAffinity(w, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
    }
    let style = GetWindowLongPtrW(button, GWL_EXSTYLE) as u32;
    assert_eq!(
        style & (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0,
        WS_EX_NOACTIVATE.0
    );
    SendMessageW(button, WM_LBUTTONDOWN, Some(WPARAM(1)), None);
    SendMessageW(button, WM_LBUTTONUP, None, Some(LPARAM(-1)));
    assert!(active());
    SendMessageW(button, WM_LBUTTONDOWN, Some(WPARAM(1)), None);
    SendMessageW(button, WM_LBUTTONUP, None, Some(LPARAM(0x00050005)));
    assert!(!active());
    assert!(!IsWindow(Some(button)).as_bool() && !IsWindow(Some(tip)).as_bool());
}
