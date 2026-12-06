//! The sole stoppable brief status window while output is absent; no focus stealing/hooks/shortcuts, and closing means permanent stop.
use super::*;
use crate::desktop::modal_shell::{self, aa, controls::Style};
use std::{cell::Cell, sync::OnceLock};
use windows::{
    core::{w, HRESULT},
    Win32::{
        Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::Controls::DRAWITEMSTRUCT,
    },
};

struct State {
    closed: Cell<bool>,
}

pub(super) struct StatusWindow {
    hwnd: HWND,
    state: Box<State>,
    label: Cell<Option<&'static str>>,
    stop_label: Cell<Option<&'static str>>,
}

impl StatusWindow {
    pub fn new() -> Result<Self> {
        unsafe {
            register()?;
            let state = Box::new(State {
                closed: Cell::new(false),
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("Otter.Native.TileStatus"),
                w!("Otter Tile"),
                WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                320,
                128,
                None,
                None,
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                Some((&*state as *const State).cast()),
            )?;
            modal_shell::apply_dark_frame(hwnd);
            let window = Self {
                hwnd,
                state,
                label: Cell::new(None),
                stop_label: Cell::new(None),
            };
            let btn = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &windows::core::HSTRING::from(crate::ui_text::text("integration-stop-output")),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_OWNERDRAW as u32),
                20,
                46,
                264,
                32,
                Some(hwnd),
                Some(HMENU(std::ptr::dangling_mut())),
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                None,
            )?;
            SendMessageW(
                btn,
                WM_SETFONT,
                Some(WPARAM(GetStockObject(DEFAULT_GUI_FONT).0 as usize)),
                Some(LPARAM(1)),
            );
            let _ = crate::desktop::dialog_controls::button(btn);
            Ok(window)
        }
    }

    pub fn stopped(&self) -> bool {
        self.state.closed.get()
    }

    pub fn show(&self, label: &'static str) {
        if self.stopped() {
            return;
        }
        let stop_label = crate::ui_text::text("integration-stop-output");
        if self.stop_label.get() != Some(stop_label) {
            let updated = unsafe {
                GetDlgItem(Some(self.hwnd), 1).and_then(|button| {
                    SetWindowTextW(button, &windows::core::HSTRING::from(stop_label))
                })
            };
            if self.stopped() {
                return;
            }
            if updated.is_ok() {
                self.stop_label.set(Some(stop_label));
            }
        }
        if self.label.get() != Some(label) {
            // A failed write leaves the title unconfirmed. Let the next output
            // tick retry, but keep the stop button available in this tick.
            self.label.set(None);
            let wide: Vec<_> = label.encode_utf16().chain(Some(0)).collect();
            // Own-thread window: use the window procedure's acknowledgement,
            // not SetWindowTextW's wrapper status.
            let written = unsafe {
                SendMessageW(
                    self.hwnd,
                    WM_SETTEXT,
                    None,
                    Some(LPARAM(wide.as_ptr() as isize)),
                )
            };
            if written.0 == 1 && !self.stopped() {
                self.label.set(Some(label));
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
        // WM_SETTEXT/ShowWindow may synchronously reenter; never write the old HWND after closure.
        if !self.stopped() && !unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn hide(&self) {
        if !self.stopped() && unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
}

impl Drop for StatusWindow {
    fn drop(&mut self) {
        if !self.stopped() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe fn register() -> Result<()> {
    static ONCE: OnceLock<std::result::Result<(), HRESULT>> = OnceLock::new();
    ONCE.get_or_init(|| {
        (|| -> Result<()> {
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: w!("Otter.Native.TileStatus"),
                ..Default::default()
            }) == 0
            {
                Err(Error::from_win32())
            } else {
                Ok(())
            }
        })()
        .map_err(|e| e.code())
    })
    .map_err(Error::from_hresult)
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    if !dc.is_invalid() {
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc).is_ok() && rc.right > 0 && rc.bottom > 0 {
            let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
                aa::fill(mem, rc, modal_shell::bg_modal());
                let old = SelectObject(mem, GetStockObject(DEFAULT_GUI_FONT));
                let _ = SetBkMode(mem, TRANSPARENT);
                let _ = SetTextColor(mem, modal_shell::bgr(modal_shell::text_muted()));
                let mut buf = [0u16; 96];
                let len = GetWindowTextW(hwnd, &mut buf) as usize;
                let mut trc = RECT {
                    left: 16,
                    top: 10,
                    right: rc.right - 16,
                    bottom: 38,
                };
                DrawTextW(
                    mem,
                    &mut buf[..len],
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                let _ = SelectObject(mem, old);
                Ok(())
            });
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (*(lp.0 as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_DRAWITEM if wp.0 == 1 && lp.0 != 0 => {
            modal_shell::controls::draw(
                &*(lp.0 as *const DRAWITEMSTRUCT),
                Style::Danger,
                modal_shell::bg_modal(),
            );
            LRESULT(1)
        }
        WM_COMMAND if wp.0 & 0xffff == 1 => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            state.closed.set(true);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "tile_output_status_tests.rs"]
mod tests;
