//! Floating `[⋮⋮ W × H ▾]` grip & preset bar anchored outside `FrameOverlay`,
//! dynamically sized for DPI and dodging `Hud` so the two bars never overlap.
#[path = "record_frame_header_input.rs"]
mod frame_header_input;
use frame_header_input::header_proc;

use super::*;
use crate::desktop::modal_shell;
use crate::ui_text;
use otter_core::record_frame_presets::FramePreset;
use std::sync::OnceLock;
use windows::{
    core::{w, Error, Result},
    Win32::{System::LibraryLoader::GetModuleHandleW, UI::HiDpi::GetDpiForWindow},
};

pub(super) const MSG_HEADER_PAN: u32 = WM_APP + 0x37E;
pub(super) const MSG_HEADER_PRESET: u32 = WM_APP + 0x37F;

pub(super) struct FrameHeader {
    hwnd: HWND,
    raw: *mut HeaderState,
}

struct HeaderState {
    frame_hwnd: HWND,
    hud_hwnd: HWND,
    rect: Cell<RECT>,
    monitor: RECT,
    drag: Cell<Option<POINT>>,
    hot: Cell<bool>,
    font_dpi: Cell<u32>,
    font: Cell<HFONT>,
}

impl HeaderState {
    pub(super) unsafe fn select_font(&self, dc: HDC, hwnd: HWND) -> HGDIOBJ {
        let dpi = GetDpiForWindow(hwnd).max(96);
        if self.font_dpi.get() != dpi || self.font.get().is_invalid() {
            let old_hf = self.font.replace(HFONT::default());
            if !old_hf.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(old_hf.0));
            }
            self.font_dpi.set(dpi);
            self.font.set(make_header_font(dpi));
        }
        let hf = self.font.get();
        let obj = if !hf.is_invalid() {
            HGDIOBJ(hf.0)
        } else {
            GetStockObject(DEFAULT_GUI_FONT)
        };
        SelectObject(dc, obj)
    }
}

impl Drop for HeaderState {
    fn drop(&mut self) {
        let hf = self.font.replace(HFONT::default());
        if !hf.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hf.0));
            }
        }
    }
}

unsafe fn make_header_font(dpi: u32) -> HFONT {
    let dpi = dpi as i32;
    let mut lf = LOGFONTW::default();
    let _ = GetObjectW(
        GetStockObject(DEFAULT_GUI_FONT),
        std::mem::size_of::<LOGFONTW>() as i32,
        Some((&mut lf as *mut LOGFONTW).cast()),
    );
    lf.lfHeight = -((12 * dpi + 48) / 96).max(1);
    lf.lfWeight = 600;
    lf.lfFaceName = [0; 32];
    for (dst, src) in lf.lfFaceName.iter_mut().zip("Consolas".encode_utf16()) {
        *dst = src;
    }
    CreateFontIndirectW(&lf)
}

pub(super) unsafe fn header_font(hwnd: HWND) -> HFONT {
    make_header_font(GetDpiForWindow(hwnd).max(96))
}

unsafe fn measure_pill_size(hwnd: HWND, r: RECT) -> (i32, i32) {
    let label = format!(
        "{} × {}",
        (r.right - r.left).max(0),
        (r.bottom - r.top).max(0)
    );
    let mut wide: Vec<u16> = label.encode_utf16().collect();
    let dc = GetDC(Some(hwnd));
    let font = header_font(hwnd);
    let mut calc = RECT::default();
    if !dc.is_invalid() {
        let old = if !font.is_invalid() {
            SelectObject(dc, HGDIOBJ(font.0))
        } else {
            HGDIOBJ::default()
        };
        DrawTextW(
            dc,
            &mut wide,
            &mut calc,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        if !old.is_invalid() {
            let _ = SelectObject(dc, old);
        }
        let _ = ReleaseDC(Some(hwnd), dc);
    }
    if !font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
    let min_w = modal_shell::px(hwnd, 128);
    let extra_w = modal_shell::px(hwnd, 48);
    (
        (calc.right - calc.left + extra_w).max(min_w),
        modal_shell::px(hwnd, 26),
    )
}

pub(in crate::desktop::record_entry) fn resolve_header_rect(
    r: RECT,
    mon: RECT,
    hud: Option<RECT>,
    w: i32,
    hgt: i32,
    pad: i32,
    gap: i32,
) -> RECT {
    let max_x = (mon.right - w).max(mon.left);
    let max_y = (mon.bottom - hgt).max(mon.top);
    let cx = |x: i32| x.clamp(mon.left, max_x);
    let box_at = |x: i32, y: i32| RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + hgt,
    };
    let overlaps = |a: RECT, b: RECT, m: i32| {
        a.left - m < b.right && a.right + m > b.left && a.top - m < b.bottom && a.bottom + m > b.top
    };
    let in_mon = |c: RECT| {
        c.left >= mon.left && c.top >= mon.top && c.right <= mon.right && c.bottom <= mon.bottom
    };

    let mut candidates = Vec::with_capacity(9);
    candidates.push(box_at(cx(r.left), r.top - pad - gap - hgt));
    candidates.push(box_at(cx(r.left), r.bottom + pad + gap));
    candidates.push(box_at(cx(r.right - w), r.top - pad - gap - hgt));
    candidates.push(box_at(cx(r.right - w), r.bottom + pad + gap));
    if let Some(hr) = hud {
        candidates.push(box_at(cx(hr.left), hr.top - gap - hgt));
        candidates.push(box_at(
            hr.right + gap,
            hr.top + ((hr.bottom - hr.top) - hgt) / 2,
        ));
        candidates.push(box_at(
            hr.left - gap - w,
            hr.top + ((hr.bottom - hr.top) - hgt) / 2,
        ));
    }
    let inset = gap.max(8);
    candidates.push(box_at(
        cx(r.left + inset),
        (r.top + inset).clamp(mon.top, max_y),
    ));
    candidates.push(box_at(
        cx(r.right - w - inset),
        (r.top + inset).clamp(mon.top, max_y),
    ));
    candidates.push(box_at(
        cx(r.left + inset),
        (r.bottom - hgt - inset).clamp(mon.top, max_y),
    ));

    let clearance = (gap / 2).max(4);
    for c in candidates {
        if in_mon(c) && !hud.is_some_and(|hr| overlaps(c, hr, clearance)) {
            return c;
        }
    }
    box_at(cx(r.left), (r.top + inset).clamp(mon.top, max_y))
}

unsafe fn header_rect(h: HWND, hud_hwnd: HWND, r: RECT, mon: RECT) -> RECT {
    let (w, hgt) = measure_pill_size(h, r);
    let pad = modal_shell::px(h, 10).max(8);
    let gap = modal_shell::px(h, 6).max(4);
    let mut hud_rc = RECT::default();
    let hud = (IsWindow(Some(hud_hwnd)).as_bool() && GetWindowRect(hud_hwnd, &mut hud_rc).is_ok())
        .then_some(hud_rc);
    resolve_header_rect(r, mon, hud, w, hgt, pad, gap)
}

fn ensure_class() -> Result<()> {
    static REG: OnceLock<bool> = OnceLock::new();
    if REG.get().is_none() {
        unsafe {
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(header_proc),
                hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
                lpszClassName: w!("Otter.Record.FrameHeader"),
                ..Default::default()
            });
        }
        let _ = REG.set(true);
    }
    Ok(())
}

impl FrameHeader {
    pub(super) unsafe fn spawn(
        frame_hwnd: HWND,
        hud_hwnd: HWND,
        rect: RECT,
        monitor: RECT,
    ) -> Result<Self> {
        ensure_class()?;
        let hr = header_rect(frame_hwnd, hud_hwnd, rect, monitor);
        let raw = Box::into_raw(Box::new(HeaderState {
            frame_hwnd,
            hud_hwnd,
            rect: Cell::new(rect),
            monitor,
            drag: Cell::new(None),
            hot: Cell::new(false),
            font_dpi: Cell::new(0),
            font: Cell::new(HFONT::default()),
        }));
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Otter.Record.FrameHeader"),
            w!("Otter Frame Header"),
            WS_POPUP,
            hr.left,
            hr.top,
            hr.right - hr.left,
            hr.bottom - hr.top,
            Some(frame_hwnd),
            None,
            Some(instance),
            Some(raw.cast()),
        )
        .inspect_err(|_| drop(Box::from_raw(raw)))?;
        let header = Self { hwnd, raw };
        crate::desktop::record_entry::appearance::attach(hwnd)?;
        modal_shell::apply_dark_frame(hwnd);
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let mut aff = 0;
        if GetWindowDisplayAffinity(hwnd, &mut aff).is_err() || aff != WDA_EXCLUDEFROMCAPTURE.0 {
            return Err(Error::from(E_ACCESSDENIED));
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(header)
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(super) unsafe fn sync_rect(&self, rect: RECT) {
        (*self.raw).rect.set(rect);
        let hr = header_rect(self.hwnd, (*self.raw).hud_hwnd, rect, (*self.raw).monitor);
        let _ = SetWindowPos(
            self.hwnd,
            Some(HWND_TOPMOST),
            hr.left,
            hr.top,
            hr.right - hr.left,
            hr.bottom - hr.top,
            SWP_NOACTIVATE,
        );
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
}

impl Drop for FrameHeader {
    fn drop(&mut self) {
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            if IsWindow(Some(self.hwnd)).as_bool() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}
