//! Excluded (`WDA_EXCLUDEFROMCAPTURE`) `3 -> 2 -> 1` breathing countdown ring centered inside `rect`.
//! Destroyed before `record_worker` starts so frame 0 has zero UI residue.
#[path = "record_countdown_paint.rs"]
mod countdown_paint;
use countdown_paint::paint;

use super::*;
use crate::software_dib::Bitmap;
use std::{cell::RefCell, sync::OnceLock};
use windows::{
    core::{w, Error, Result},
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::GdiFlush,
        },
        System::LibraryLoader::GetModuleHandleW,
    },
};

pub(in crate::desktop::record_entry) const MSG_COUNTDOWN_CANCEL: u32 = WM_APP + 0x37C;
pub(in crate::desktop::record_entry) const MSG_COUNTDOWN_DONE: u32 = WM_APP + 0x37D;
const TICK_ID: usize = 0x4344;
const TOTAL_MS: u64 = 3_000;

pub(in crate::desktop::record_entry) struct CountdownOverlay {
    hwnd: HWND,
    raw: *mut State,
}

struct State {
    hud_hwnd: HWND,
    pos: POINT,
    side: i32,
    started: Instant,
    done_sent: Cell<bool>,
    ticket: usize,
    // Release the render target before its bound DC/bitmap.
    canvas: RefCell<Option<(ID2D1DCRenderTarget, Bitmap, IDWriteTextFormat)>>,
}

fn ensure_class() -> Result<()> {
    static REG: OnceLock<bool> = OnceLock::new();
    if REG.get().is_none() {
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
                lpszClassName: w!("Otter.Record.Countdown"),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        let _ = REG.set(true);
    }
    Ok(())
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(h, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const State;
    if ptr.is_null() {
        return DefWindowProcW(h, msg, wp, lp);
    }
    let st = &*ptr;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let _ = PostMessageW(
                Some(st.hud_hwnd),
                MSG_COUNTDOWN_CANCEL,
                WPARAM(st.ticket),
                LPARAM(h.0 as isize),
            );
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TICK_ID => {
            if st.started.elapsed().as_millis() as u64 >= TOTAL_MS {
                if !st.done_sent.replace(true) {
                    let _ = KillTimer(Some(h), TICK_ID);
                    let _ = PostMessageW(
                        Some(st.hud_hwnd),
                        MSG_COUNTDOWN_DONE,
                        WPARAM(st.ticket),
                        LPARAM(h.0 as isize),
                    );
                }
            } else {
                let _ = paint(h, st);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

impl CountdownOverlay {
    pub(in crate::desktop::record_entry) unsafe fn spawn(
        hud_hwnd: HWND,
        rect: RECT,
    ) -> Result<Self> {
        ensure_class()?;
        let side = modal_shell::px(hud_hwnd, 136).max(72);
        let pos = POINT {
            x: (rect.left + rect.right - side) / 2,
            y: (rect.top + rect.bottom - side) / 2,
        };
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let raw = Box::into_raw(Box::new(State {
            hud_hwnd,
            pos,
            side,
            started: Instant::now(),
            done_sent: Cell::new(false),
            ticket: NEXT.fetch_add(1, Ordering::Relaxed),
            canvas: RefCell::new(None),
        }));
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Otter.Record.Countdown"),
            w!("Otter Countdown"),
            WS_POPUP,
            pos.x,
            pos.y,
            side,
            side,
            Some(hud_hwnd),
            None,
            Some(instance),
            Some(raw.cast()),
        )
        .inspect_err(|_| drop(Box::from_raw(raw)))?;
        let overlay = Self { hwnd, raw };
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        if GetWindowDisplayAffinity(hwnd, &mut affinity).is_err()
            || affinity != WDA_EXCLUDEFROMCAPTURE.0
        {
            return Err(Error::from(E_ACCESSDENIED));
        }
        paint(hwnd, &*raw)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if SetTimer(Some(hwnd), TICK_ID, 33, None) == 0 {
            return Err(Error::from_win32());
        }
        Ok(overlay)
    }

    pub(super) fn matches(&self, wp: WPARAM, lp: LPARAM) -> bool {
        self.hwnd.0 as isize == lp.0 && unsafe { (*self.raw).ticket == wp.0 }
    }

    pub(super) fn seconds_left(&self) -> u64 {
        let elapsed = unsafe { (*self.raw).started.elapsed().as_millis() as u64 };
        TOTAL_MS.saturating_sub(elapsed).div_ceil(1000)
    }

    pub(in crate::desktop::record_entry) fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for CountdownOverlay {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TICK_ID);
            if IsWindow(Some(self.hwnd)).as_bool() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}

pub(super) fn consume(slot: &RefCell<Option<CountdownOverlay>>, wp: WPARAM, lp: LPARAM) -> bool {
    let mut slot = slot.borrow_mut();
    if !slot.as_ref().is_some_and(|overlay| overlay.matches(wp, lp)) {
        return false;
    }
    let overlay = slot.take();
    drop(slot);
    drop(overlay);
    true
}
