//! Viewer-owned read-only text window; no network/timers/threads, and sensitive text is destroyed on closure/revocation.
use crate::live_relay_viewer_business::Business;
use std::{
    cell::Cell,
    sync::{Arc, OnceLock},
};
use windows::{
    core::{w, Error, Result, HRESULT, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{
                SetWindowTheme, EM_GETFIRSTVISIBLELINE, EM_GETSEL, EM_LINESCROLL, EM_SETLIMITTEXT,
                EM_SETSEL,
            },
            WindowsAndMessaging::*,
        },
    },
};
#[path = "composition_relay_observation_text.rs"]
mod text;
struct State {
    edit: Cell<HWND>,
}
pub(crate) struct Window {
    hwnd: HWND,
    state: Box<State>,
    shown: Option<Arc<Business>>,
    initialized: bool,
    language: crate::ui_text::DisplayLanguage,
}
impl Window {
    pub(super) fn new(owner: HWND) -> Result<Self> {
        unsafe {
            register()?;
            let state = Box::new(State {
                edit: Cell::new(HWND::default()),
            });
            let mut rect = RECT::default();
            GetWindowRect(owner, &mut rect)?;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("Otter.Native.LiveObservations"),
                &windows::core::HSTRING::from(crate::ui_text::text(
                    "integration-observations-title",
                )),
                WS_OVERLAPPEDWINDOW,
                rect.left.saturating_add(24),
                rect.top.saturating_add(24),
                720,
                560,
                Some(owner),
                None,
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                Some((&*state as *const State).cast()),
            )?;
            let window = Self {
                hwnd,
                state,
                shown: None,
                initialized: false,
                language: crate::ui_text::current_language(),
            };
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            crate::desktop::modal_shell::apply_dark_frame(hwnd);
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WINDOW_STYLE(
                        (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_AUTOHSCROLL) as u32,
                    ),
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )?;
            window.state.edit.set(edit);
            let _ = SetWindowTheme(edit, w!("DarkMode_Explorer"), None);
            let font = GetStockObject(DEFAULT_GUI_FONT);
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(
                edit,
                EM_SETLIMITTEXT,
                Some(WPARAM(text::MAX_TEXT)),
                Some(LPARAM(0)),
            );
            layout(hwnd, &window.state)?;
            Ok(window)
        }
    }
    pub(super) fn handle(&self) -> Option<HWND> {
        unsafe {
            (IsWindow(Some(self.hwnd)).as_bool()
                && GetWindowLongPtrW(self.hwnd, GWLP_USERDATA)
                    == &*self.state as *const State as isize)
                .then_some(self.hwnd)
        }
    }
    pub(super) fn update(&mut self, business: Option<Arc<Business>>) -> Result<()> {
        let Some(hwnd) = self.handle() else {
            return Ok(());
        };
        let language = crate::ui_text::current_language();
        if self.initialized
            && self.language == language
            && match (&self.shown, &business) {
                (Some(a), Some(b)) => a.same_display(b),
                (None, None) => true,
                _ => false,
            }
        {
            return Ok(());
        }
        let value = HSTRING::from(text::render(business.as_deref()));
        // Standard EDIT sends synchronous notifications; hold no Relay/Host/panel RefCell borrow across reentrancy.
        unsafe {
            if self.language != language {
                SetWindowTextW(
                    hwnd,
                    &HSTRING::from(crate::ui_text::text("integration-observations-title")),
                )?;
                if self.handle().is_none() {
                    return Ok(());
                }
            }
            let edit = self.state.edit.get();
            let mut start = 0u32;
            let mut end = 0u32;
            SendMessageW(
                edit,
                EM_GETSEL,
                Some(WPARAM(&mut start as *mut _ as usize)),
                Some(LPARAM(&mut end as *mut _ as isize)),
            );
            let first = SendMessageW(
                edit,
                EM_GETFIRSTVISIBLELINE,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            )
            .0;
            SetWindowTextW(edit, &value)?;
            // SETTEXT may synchronously destroy owner; restore selection/reading position only after confirming the same window, never writing potentially reused HWNDs.
            if self.handle().is_none() {
                return Ok(());
            }
            SendMessageW(
                edit,
                EM_SETSEL,
                Some(WPARAM(start as usize)),
                Some(LPARAM(end as isize)),
            );
            let current = SendMessageW(
                edit,
                EM_GETFIRSTVISIBLELINE,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            )
            .0;
            SendMessageW(
                edit,
                EM_LINESCROLL,
                Some(WPARAM(0)),
                Some(LPARAM(first.saturating_sub(current))),
            );
        }
        if self.handle().is_some() {
            self.shown = business;
            self.initialized = true;
            self.language = language;
        }
        Ok(())
    }
    pub(super) fn show(&self) {
        if let Some(hwnd) = self.handle() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
    #[cfg(test)]
    pub(super) fn edit(&self) -> HWND {
        self.state.edit.get()
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.handle().is_some() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
unsafe fn layout(hwnd: HWND, state: &State) -> Result<()> {
    if state.edit.get().is_invalid() {
        return Ok(());
    }
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    let pad = crate::desktop::modal_shell::px(hwnd, 8);
    MoveWindow(
        state.edit.get(),
        pad,
        pad,
        (rect.right - rect.left - pad * 2).max(0),
        (rect.bottom - rect.top - pad * 2).max(0),
        true,
    )
}
unsafe fn register() -> Result<()> {
    static REGISTERED: OnceLock<std::result::Result<(), HRESULT>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            (|| -> Result<()> {
                if RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
                    hCursor: LoadCursorW(None, IDC_ARROW)?,
                    lpszClassName: w!("Otter.Native.LiveObservations"),
                    ..Default::default()
                }) == 0
                {
                    return Err(Error::from_win32());
                }
                Ok(())
            })()
            .map_err(|e| e.code())
        })
        .map_err(Error::from_hresult)
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    if message == WM_SIZE {
        if let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() {
            if layout(hwnd, state).is_err() {
                let _ = DestroyWindow(hwnd);
            }
            let _ = InvalidateRect(Some(hwnd), None, true);
            return LRESULT(0);
        }
    }
    if message == WM_ERASEBKGND && wp.0 != 0 {
        use crate::desktop::modal_shell::{self, aa, px};
        let dc = HDC(wp.0 as *mut _);
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc).is_ok() {
            aa::fill(dc, rc, modal_shell::bg_modal());
            let pad = px(hwnd, 7);
            if rc.right > pad * 2 && rc.bottom > pad * 2 {
                aa::rounded(
                    dc,
                    RECT {
                        left: pad,
                        top: pad,
                        right: rc.right - pad,
                        bottom: rc.bottom - pad,
                    },
                    0,
                    modal_shell::BG_CARD,
                    modal_shell::BORDER_CARD,
                );
            }
        }
        return LRESULT(1);
    }
    if matches!(message, WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT) {
        use crate::desktop::modal_shell;
        let dc = HDC(wp.0 as *mut _);
        let bg = modal_shell::bgr(modal_shell::BG_CARD);
        let _ = SetTextColor(dc, modal_shell::bgr(modal_shell::text_main()));
        let _ = SetBkColor(dc, bg);
        let _ = SetBkMode(dc, OPAQUE);
        SetDCBrushColor(dc, bg);
        return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
    }
    DefWindowProcW(hwnd, message, wp, lp)
}
