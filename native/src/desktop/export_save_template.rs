//! Neuro-themed one-stop export dialog layout and custom dark quality slider control.
use crate::desktop::dialog_controls;
use std::cell::Cell;
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

pub(super) const QUALITY_ID: i32 = 105;
pub(super) const PREVIEW_ID: i32 = 310;
pub(super) const BROWSE_ID: i32 = 106;
pub(super) const DIR_EDIT_ID: i32 = 107;
pub(super) const FILE_EDIT_ID: i32 = 108;
pub(super) const QUALITY_CHANGED: u16 = 0x5101;
const SLIDER_SUBCLASS: usize = 0x455851;

struct SliderData {
    min: u8,
    command: i32,
    value: Cell<u8>,
}

pub(super) struct QualitySlider {
    hwnd: HWND,
    data: *const SliderData,
}

impl QualitySlider {
    pub(super) unsafe fn create(parent: HWND, rect: RECT, initial: u8) -> Result<Self> {
        Self::range(parent, rect, initial, QUALITY_ID, 1)
    }
    pub(super) unsafe fn range(
        parent: HWND,
        rect: RECT,
        initial: u8,
        command: i32,
        min: u8,
    ) -> Result<Self> {
        let data = Box::into_raw(Box::new(SliderData {
            min,
            command,
            value: Cell::new(initial.clamp(min, 100)),
        }));
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0100), // SS_NOTIFY
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            Some(parent),
            Some(HMENU(command as usize as *mut _)),
            None,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                drop(Box::from_raw(data));
                return Err(e);
            }
        };
        if !SetWindowSubclass(hwnd, Some(slider_proc), SLIDER_SUBCLASS, data as usize).as_bool() {
            let _ = DestroyWindow(hwnd);
            drop(Box::from_raw(data));
            return Err(windows::core::Error::from_win32());
        }
        Ok(Self { hwnd, data })
    }

    pub(super) unsafe fn value(&self) -> u8 {
        (*self.data).value.get()
    }

    pub(super) unsafe fn set_enabled(&self, enabled: bool) {
        let _ = EnableWindow(self.hwnd, enabled);
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
}

unsafe fn set_from_x(hwnd: HWND, data: &SliderData, x: i32) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    let pad = 6;
    let span = (rc.right - rc.left - pad * 2).max(1);
    let ratio = ((x - pad) as f32 / span as f32).clamp(0.0, 1.0);
    let next = (f32::from(data.min) + ratio * f32::from(100 - data.min)).round() as u8;
    if data.value.replace(next) != next {
        let _ = InvalidateRect(Some(hwnd), None, false);
        if let Ok(parent) = GetParent(hwnd) {
            let wp = (usize::from(QUALITY_CHANGED) << 16) | data.command as usize;
            let _ = SendMessageW(
                parent,
                WM_COMMAND,
                Some(WPARAM(wp)),
                Some(LPARAM(hwnd.0 as isize)),
            );
        }
    }
}

unsafe fn paint_slider(hwnd: HWND, dc: HDC, data: &SliderData) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let p = dialog_controls::skin::palette(hwnd);
    let enabled = IsWindowEnabled(hwnd).as_bool();
    let focused = GetFocus() == hwnd;
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    let fill = |l: i32, t: i32, r: i32, b: i32, rgb: u32| {
        if r > l && b > t {
            SetDCBrushColor(dc, dialog_controls::color(rgb));
            FillRect(
                dc,
                &RECT {
                    left: l,
                    top: t,
                    right: r,
                    bottom: b,
                },
                brush,
            );
        }
    };
    fill(rc.left, rc.top, rc.right, rc.bottom, p.surface);
    let pad = 6;
    let cy = (rc.top + rc.bottom) / 2;
    let track_h = 4;
    fill(
        rc.left + pad,
        cy - track_h / 2,
        rc.right - pad,
        cy + track_h / 2,
        p.control,
    );
    let span = (rc.right - rc.left - pad * 2).max(1);
    let range = i32::from(100 - data.min);
    let knob_x =
        rc.left + pad + (i32::from(data.value.get() - data.min) * span + range / 2) / range;
    let accent = if enabled { p.signal } else { p.muted };
    fill(
        rc.left + pad,
        cy - track_h / 2,
        knob_x,
        cy + track_h / 2,
        accent,
    );
    let kw = 4;
    let kh = ((rc.bottom - rc.top) / 2 - 2).clamp(5, 9);
    fill(
        knob_x - kw,
        cy - kh,
        knob_x + kw,
        cy + kh,
        if enabled { p.text } else { p.muted },
    );
    if focused && enabled {
        SetDCBrushColor(dc, dialog_controls::color(p.signal));
        FrameRect(dc, &rc, brush);
    }
}

unsafe extern "system" fn slider_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    let data = &*(raw as *const SliderData);
    match msg {
        WM_GETDLGCODE => LRESULT(DLGC_WANTARROWS as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                paint_slider(hwnd, dc, data);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            paint_slider(hwnd, HDC(wp.0 as *mut _), data);
            LRESULT(0)
        }
        WM_LBUTTONDOWN if IsWindowEnabled(hwnd).as_bool() => {
            let _ = SetFocus(Some(hwnd));
            SetCapture(hwnd);
            set_from_x(hwnd, data, lp.0 as i16 as i32);
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == hwnd => {
            set_from_x(hwnd, data, lp.0 as i16 as i32);
            LRESULT(0)
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            set_from_x(hwnd, data, lp.0 as i16 as i32);
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_KEYDOWN if IsWindowEnabled(hwnd).as_bool() => {
            let cur = data.value.get();
            let next = match wp.0 as u16 {
                0x25 | 0x28 => cur.saturating_sub(1).max(data.min),
                0x27 | 0x26 => (cur + 1).min(100),
                0x24 => data.min,
                0x23 => 100,
                _ => cur,
            };
            if data.value.replace(next) != next {
                let _ = InvalidateRect(Some(hwnd), None, false);
                if let Ok(parent) = GetParent(hwnd) {
                    let cmd = (usize::from(QUALITY_CHANGED) << 16) | data.command as usize;
                    let _ = SendMessageW(
                        parent,
                        WM_COMMAND,
                        Some(WPARAM(cmd)),
                        Some(LPARAM(hwnd.0 as isize)),
                    );
                }
            }
            LRESULT(0)
        }
        WM_ENABLE => {
            let _ = InvalidateRect(Some(hwnd), None, false);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let _ = InvalidateRect(Some(hwnd), None, false);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(slider_proc), id);
            drop(Box::from_raw(raw as *mut SliderData));
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}
