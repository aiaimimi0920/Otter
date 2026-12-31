//! Reusable dark-glass horizontal range slider (`i32` min..=max) with mouse drag,
//! keyboard arrows, visibility toggle, and `(SLIDER_CHANGED << 16) | id` notifications.
use crate::desktop::modal_shell::{self, accent, text_main, text_muted, BG_CARD, BORDER_FIELD};
use crate::win_prelude::windowsandmessaging::*;
use std::{cell::Cell, rc::Rc};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetStockObject, InvalidateRect, RoundRect, SelectObject,
    SetDCBrushColor, SetDCPenColor, DC_BRUSH, DC_PEN, HBRUSH, HDC, HGDIOBJ, HPEN, PAINTSTRUCT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

pub(in crate::desktop) const SLIDER_CHANGED: u16 = 0x5101;
const SUBCLASS_ID: usize = 0x4F54_534C;

struct SliderState {
    alive: Cell<bool>,
    min: i32,
    max: i32,
    command: i32,
    bg_rgb: u32,
    accent_thumb: Cell<bool>,
    value: Cell<i32>,
}

pub(in crate::desktop) struct RangeSlider {
    hwnd: HWND,
    state: Rc<SliderState>,
}

impl RangeSlider {
    pub(in crate::desktop) unsafe fn create_dlu(
        parent: HWND,
        dlu: [i32; 4],
        command: i32,
        min: i32,
        max: i32,
        initial: i32,
        bg_rgb: u32,
    ) -> Result<Self> {
        let mut rc = RECT {
            left: dlu[0],
            top: dlu[1],
            right: dlu[0] + dlu[2],
            bottom: dlu[1] + dlu[3],
        };
        MapDialogRect(parent, &mut rc)?;
        Self::create_px(parent, rc, command, min, max, initial, bg_rgb)
    }

    pub(in crate::desktop) unsafe fn create_px(
        parent: HWND,
        rc: RECT,
        command: i32,
        min: i32,
        max: i32,
        initial: i32,
        bg_rgb: u32,
    ) -> Result<Self> {
        let hi = max.max(min + 1);
        let state = Rc::new(SliderState {
            alive: Cell::new(true),
            min,
            max: hi,
            command,
            bg_rgb,
            accent_thumb: Cell::new(false),
            value: Cell::new(initial.clamp(min, hi)),
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0100),
            rc.left,
            rc.top,
            (rc.right - rc.left).max(16),
            (rc.bottom - rc.top).max(12),
            Some(parent),
            Some(HMENU(command as usize as *mut _)),
            None,
            None,
        )?;
        let raw = Rc::into_raw(state.clone());
        if !SetWindowSubclass(hwnd, Some(proc), SUBCLASS_ID, raw as usize).as_bool() {
            let error = windows::core::Error::from_win32();
            let _ = DestroyWindow(hwnd);
            drop(Rc::from_raw(raw));
            return Err(error);
        }
        Ok(Self { hwnd, state })
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        if self.state.alive.get() {
            self.hwnd
        } else {
            HWND::default()
        }
    }

    /// Opt in at creation, before the parent dialog is presented.
    pub(in crate::desktop) unsafe fn with_accent_thumb(self) -> Self {
        self.state.accent_thumb.set(true);
        self
    }

    pub(in crate::desktop) unsafe fn value(&self) -> i32 {
        self.state.value.get()
    }

    pub(in crate::desktop) unsafe fn set_value(&self, next: i32) {
        let s = &*self.state;
        let clamped = next.clamp(s.min, s.max);
        if s.alive.get() && s.value.replace(clamped) != clamped {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub(in crate::desktop) unsafe fn set_visible(&self, visible: bool) {
        if !self.state.alive.get() {
            return;
        }
        modal_shell::set_child_visible_quiet(self.hwnd, visible);
        if self.state.alive.get() && IsWindowEnabled(self.hwnd).as_bool() != visible {
            let _ = EnableWindow(self.hwnd, visible);
        }
    }
}

unsafe fn notify(hwnd: HWND, s: &SliderState) {
    let _ = InvalidateRect(Some(hwnd), None, false);
    if let Ok(parent) = GetParent(hwnd) {
        let wp = (usize::from(SLIDER_CHANGED) << 16) | (s.command as u16 as usize);
        let _ = SendMessageW(
            parent,
            WM_COMMAND,
            Some(WPARAM(wp)),
            Some(LPARAM(hwnd.0 as isize)),
        );
    }
}

unsafe fn set_from_x(hwnd: HWND, s: &SliderState, x: i32) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    let pad = modal_shell::px(hwnd, 7);
    let span = (rc.right - rc.left - pad * 2).max(1);
    let ratio = ((x - pad) as f32 / span as f32).clamp(0.0, 1.0);
    let next = (s.min as f32 + ratio * (s.max - s.min) as f32).round() as i32;
    if s.value.replace(next) != next {
        notify(hwnd, s);
    }
}

unsafe fn paint(hwnd: HWND, out_dc: HDC, s: &SliderState) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let _ = neuro_mini_ui::paint_batch::control(out_dc, rc, |dc| {
        let enabled = IsWindowEnabled(hwnd).as_bool();
        let focused = GetFocus() == hwnd;
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let pen = HPEN(GetStockObject(DC_PEN).0);
        let ob = SelectObject(dc, HGDIOBJ(brush.0));
        let op = SelectObject(dc, HGDIOBJ(pen.0));

        let colors = modal_shell::theme(hwnd).map(|t| t.colors());
        SetDCBrushColor(dc, modal_shell::bgr(colors.map_or(s.bg_rgb, |c| c.panel)));
        FillRect(dc, &rc, brush);

        let pad = modal_shell::px(hwnd, 7);
        let cy = (rc.top + rc.bottom) / 2;
        let th = modal_shell::px(hwnd, 4).max(3);
        let track = if let Some(c) = colors {
            c.edge
        } else if s.accent_thumb.get() {
            0x424C5A
        } else {
            0x262E3B
        };
        SetDCBrushColor(dc, modal_shell::bgr(track));
        SetDCPenColor(dc, modal_shell::bgr(track));
        let _ = RoundRect(
            dc,
            rc.left + pad,
            cy - th / 2,
            rc.right - pad,
            cy + (th + 1) / 2,
            th,
            th,
        );

        let span = (rc.right - rc.left - pad * 2).max(1);
        let range = (s.max - s.min).max(1);
        let kx = rc.left + pad + ((s.value.get() - s.min) * span + range / 2) / range;
        let active_rgb = if enabled {
            colors.map_or_else(accent, |c| c.accent)
        } else {
            colors.map_or_else(text_muted, |c| c.disabled)
        };
        if kx > rc.left + pad {
            SetDCBrushColor(dc, modal_shell::bgr(active_rgb));
            SetDCPenColor(dc, modal_shell::bgr(active_rgb));
            let _ = RoundRect(
                dc,
                rc.left + pad,
                cy - th / 2,
                kx,
                cy + (th + 1) / 2,
                th,
                th,
            );
        }

        if s.accent_thumb.get() {
            let radius = pad.min((rc.bottom - rc.top) / 2);
            let thumb = RECT {
                left: kx - radius,
                top: cy - radius,
                right: kx + radius,
                bottom: cy + radius,
            };
            let edge = if focused && enabled {
                colors.map_or_else(text_main, |c| c.text)
            } else {
                active_rgb
            };
            modal_shell::aa::rounded(dc, thumb, radius, active_rgb, edge);
        } else {
            let kr = modal_shell::px(hwnd, 6).max(4);
            let fill = if enabled {
                colors.map_or_else(text_main, |c| c.text)
            } else {
                colors.map_or(BG_CARD, |c| c.control)
            };
            let edge = if focused && enabled {
                active_rgb
            } else {
                colors.map_or(BORDER_FIELD, |c| c.edge)
            };
            SetDCBrushColor(dc, modal_shell::bgr(fill));
            SetDCPenColor(dc, modal_shell::bgr(edge));
            let _ = RoundRect(dc, kx - kr, cy - kr, kx + kr, cy + kr, kr * 2, kr * 2);
        }
        let _ = SelectObject(dc, ob);
        let _ = SelectObject(dc, op);
        Ok(())
    });
}

unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    // Parent callbacks can destroy both the slider window and its Rust handle.
    let ptr = raw as *const SliderState;
    Rc::increment_strong_count(ptr);
    let keep = Rc::from_raw(ptr);
    let s = &*keep;
    match msg {
        WM_GETDLGCODE => LRESULT(DLGC_WANTARROWS as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                paint(hwnd, dc, s);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            paint(hwnd, HDC(wp.0 as *mut _), s);
            LRESULT(0)
        }
        WM_LBUTTONDOWN if IsWindowEnabled(hwnd).as_bool() => {
            let _ = SetFocus(Some(hwnd));
            if s.alive.get() {
                SetCapture(hwnd);
            }
            if s.alive.get() {
                set_from_x(hwnd, s, lp.0 as i16 as i32);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == hwnd => {
            set_from_x(hwnd, s, lp.0 as i16 as i32);
            LRESULT(0)
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            set_from_x(hwnd, s, lp.0 as i16 as i32);
            if s.alive.get() && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_KEYDOWN if IsWindowEnabled(hwnd).as_bool() => {
            let cur = s.value.get();
            let next = match wp.0 as u16 {
                0x25 | 0x28 => (cur - 1).max(s.min),
                0x27 | 0x26 => (cur + 1).min(s.max),
                0x24 => s.min,
                0x23 => s.max,
                _ => cur,
            };
            if s.value.replace(next) != next {
                notify(hwnd, s);
            }
            LRESULT(0)
        }
        WM_ENABLE | WM_SETFOCUS | WM_KILLFOCUS => {
            let _ = InvalidateRect(Some(hwnd), None, false);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(proc), id);
            s.alive.set(false);
            drop(Rc::from_raw(ptr));
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

#[test]
fn slider_handle_survives_child_teardown_without_addressing_a_reused_hwnd() {
    unsafe {
        let parent = crate::desktop::Window(
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                100,
                30,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let slider = RangeSlider::create_px(parent.0, RECT::default(), 12, 0, 10, 4, 0).unwrap();
        assert_eq!(Rc::strong_count(&slider.state), 2);
        DestroyWindow(slider.hwnd()).unwrap();
        assert!(slider.hwnd().is_invalid());
        slider.set_value(9);
        slider.set_visible(true);
        assert_eq!(slider.value(), 4);
        assert_eq!(Rc::strong_count(&slider.state), 1);
    }
}
