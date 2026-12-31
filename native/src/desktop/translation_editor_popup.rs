//! Redirect only the translation input box, without changing how the pin itself is composed.
use super::Theme;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateSolidBrush, DeleteObject, RedrawWindow, SetBkColor, SetTextColor, HBRUSH,
    HDC, HGDIOBJ, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW,
};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

struct Palette {
    paper: COLORREF,
    ink: COLORREF,
    brush: HBRUSH,
}

impl Drop for Palette {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.brush.0));
        }
    }
}

pub(super) struct Window {
    host: super::super::Window,
    origin: POINT,
    // Drop the HWND before freeing its synchronous WM_CTLCOLOR data.
    _palette: Box<Palette>,
}

pub(super) fn color([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
}

impl Window {
    pub(super) unsafe fn new(owner: HWND, bounds: [f32; 4], theme: Theme) -> Result<(Self, f32)> {
        let dpi = GetDpiForWindow(owner).max(1) as f32 / 96.;
        let [l, t, r, b] = bounds.map(|n| (n * dpi).round() as i32);
        let mut client = RECT::default();
        GetClientRect(owner, &mut client)?;
        if client.right <= 2
            || client.bottom <= 2
            || r <= 0
            || b <= 0
            || l >= client.right
            || t >= client.bottom
        {
            return Err(Error::new(
                E_INVALIDARG,
                "Translation block is outside the pin",
            ));
        }
        let origin = POINT {
            x: l.max(0),
            y: t.max(0),
        };
        let width = (r.min(client.right) - origin.x).max(1);
        let height = (b.min(client.bottom) - origin.y).max(1);
        let class = w!("Otter.Native.Translation.Inline");
        if RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: class,
            ..Default::default()
        }) == 0
            && GetLastError() != ERROR_CLASS_ALREADY_EXISTS
        {
            return Err(Error::from_win32());
        }
        let mut affinity = 0;
        GetWindowDisplayAffinity(owner, &mut affinity)?;
        let paper = color(theme.paper);
        let palette = Box::new(Palette {
            paper,
            ink: color(theme.ink),
            brush: CreateSolidBrush(paper),
        });
        if palette.brush.is_invalid() {
            return Err(Error::from_win32());
        }
        let mut screen = origin;
        ClientToScreen(owner, &mut screen).ok()?;
        // The pin has WS_EX_NOREDIRECTIONBITMAP; use an owned, normally redirected GDI surface.
        let host = super::super::Window(CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            &HSTRING::from(crate::ui_text::text("translate-block-edit")),
            WS_POPUP | WS_CLIPCHILDREN,
            screen.x,
            screen.y,
            width,
            height,
            Some(owner),
            None,
            None,
            Some((&*palette as *const Palette).cast()),
        )?);
        SetWindowDisplayAffinity(host.0, WINDOW_DISPLAY_AFFINITY(affinity))?;
        Ok((
            Self {
                host,
                origin,
                _palette: palette,
            },
            dpi,
        ))
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.host.0
    }

    pub(super) fn origin(&self) -> POINT {
        self.origin
    }
}

pub(in crate::desktop) unsafe fn show(popup: HWND, input: HWND, at_end: bool) -> Result<()> {
    let _ = ShowWindow(popup, SW_SHOWNOACTIVATE);
    RedrawWindow(
        Some(popup),
        None,
        None,
        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
    )
    .ok()?;
    let _ = SetFocus(Some(input));
    if GetFocus() != input || !IsWindowVisible(input).as_bool() {
        return Err(Error::new(
            E_FAIL,
            "Translation edit did not acquire visible focus",
        ));
    }
    if at_end {
        let end = GetWindowTextLengthW(input) as usize;
        SendMessageW(
            input,
            EM_SETSEL,
            Some(WPARAM(end)),
            Some(LPARAM(end as isize)),
        );
    }
    Ok(())
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                (*(lp.0 as *const CREATESTRUCTW)).lpCreateParams as isize,
            );
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            if let Some(p) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Palette).as_ref() {
                let dc = HDC(wp.0 as *mut _);
                SetBkColor(dc, p.paper);
                SetTextColor(dc, p.ink);
                return LRESULT(p.brush.0 as isize);
            }
        }
        WM_CLOSE => {
            if let Ok(input) = GetWindow(hwnd, GW_CHILD) {
                super::cancel(input);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
