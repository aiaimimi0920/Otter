//! Click-through, capture-excluded `#ffd438` yellow hover-highlight overlay (`WS_EX_LAYERED | WS_EX_TRANSPARENT`)
//! illuminating the exact desktop Pin, specific Pin layers, or local-image thumbnail referenced by `@rXXXX`.
#[path = "pin_ai_yellow_highlight_dib.rs"]
mod dib;

use super::target::{dip_px, topmost_ex_style};
use crate::desktop::image::Image;
use crate::win_prelude::foundation::*;
use dib::{
    blit_thumbnail_opaque, draw_uid_badge, fill_alpha_rect, present_dib, stroke_alpha_rect,
    YELLOW_RGB,
};
use std::{cell::Cell, rc::Rc, sync::OnceLock};
use windows::core::{w, Error, Result};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, IsWindowVisible,
    RegisterClassW, SetWindowDisplayAffinity, SetWindowLongPtrW, ShowWindow, GWLP_USERDATA,
    HTTRANSPARENT, MA_NOACTIVATE, SW_HIDE, WDA_EXCLUDEFROMCAPTURE, WM_MOUSEACTIVATE, WM_NCDESTROY,
    WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_POPUP,
};

struct HighlightRoute {
    hwnd: Cell<HWND>,
}

pub(in crate::desktop) struct YellowHighlightOverlay {
    route: Rc<HighlightRoute>,
}

impl YellowHighlightOverlay {
    pub(in crate::desktop) unsafe fn new(owner: HWND) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Otter.Native.AiYellowHighlight");
        static CLASS: OnceLock<std::result::Result<(), windows::core::HRESULT>> = OnceLock::new();
        CLASS
            .get_or_init(|| {
                let wc = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(highlight_proc),
                    ..Default::default()
                };
                if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    Err(Error::from_win32().code())
                } else {
                    Ok(())
                }
            })
            .map_err(Error::from)?;

        let route = Rc::new(HighlightRoute {
            hwnd: Cell::new(HWND::default()),
        });
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | topmost_ex_style(owner),
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            16,
            16,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        route.hwnd.set(hwnd);
        let raw = Rc::into_raw(route.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        Ok(Self { route })
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.route.hwnd.get()
    }

    pub(in crate::desktop) unsafe fn hide(&self) {
        let h = self.hwnd();
        if !h.is_invalid() && IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }

    /// Highlight a target Pin (`sub_rects` empty) or specific target layer(s) within that Pin (`sub_rects` non-empty).
    pub(in crate::desktop) unsafe fn present_pin_or_layers(
        &self,
        owner: HWND,
        pin_rect: RECT,
        sub_rects: &[RECT],
        uid: &str,
    ) -> Result<()> {
        let h = self.hwnd();
        if h.is_invalid() {
            return Ok(());
        }
        let w = (pin_rect.right - pin_rect.left).clamp(16, 4096);
        let h_px = (pin_rect.bottom - pin_rect.top).clamp(16, 4096);
        let dpi = GetDpiForWindow(owner).max(96);
        let border = dip_px(2, dpi).max(2);
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h_px,
        };
        let pos = POINT {
            x: pin_rect.left,
            y: pin_rect.top,
        };

        present_dib(h, owner, pos, (w, h_px), |mem, buf| {
            buf.fill(0);
            if sub_rects.is_empty() {
                fill_alpha_rect(buf, (w, h_px), full, YELLOW_RGB, 42);
                stroke_alpha_rect(buf, (w, h_px), full, border + 1, YELLOW_RGB, 240);
            } else {
                stroke_alpha_rect(buf, (w, h_px), full, 1.max(border - 1), YELLOW_RGB, 128);
                for sr in sub_rects {
                    let local = RECT {
                        left: (sr.left - pin_rect.left).clamp(0, w),
                        top: (sr.top - pin_rect.top).clamp(0, h_px),
                        right: (sr.right - pin_rect.left).clamp(0, w),
                        bottom: (sr.bottom - pin_rect.top).clamp(0, h_px),
                    };
                    if local.right > local.left && local.bottom > local.top {
                        fill_alpha_rect(buf, (w, h_px), local, YELLOW_RGB, 62);
                        stroke_alpha_rect(buf, (w, h_px), local, border, YELLOW_RGB, 245);
                    }
                }
            }
            draw_uid_badge(mem, buf, (w, h_px), uid, None, dpi);
        })
    }

    /// Show a yellow-bordered floating thumbnail preview card above/beside `anchor` for a local file reference.
    pub(in crate::desktop) unsafe fn present_local_file_card(
        &self,
        owner: HWND,
        anchor: RECT,
        uid: &str,
        label: &str,
        image: &Image,
    ) -> Result<()> {
        let h = self.hwnd();
        if h.is_invalid() {
            return Ok(());
        }
        let dpi = GetDpiForWindow(owner).max(96);
        let card_w = dip_px(184, dpi);
        let card_h = dip_px(108, dpi);
        let work = crate::desktop::tool_panel::position::work_area(&anchor).unwrap_or(RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        });
        let x = (anchor.right - card_w).clamp(work.left, (work.right - card_w).max(work.left));
        let above = anchor.top - dip_px(6, dpi) - card_h;
        let y = if above >= work.top {
            above
        } else {
            (anchor.bottom + dip_px(6, dpi)).min((work.bottom - card_h).max(work.top))
        };
        let border = dip_px(2, dpi).max(2);
        let full = RECT {
            left: 0,
            top: 0,
            right: card_w,
            bottom: card_h,
        };

        present_dib(h, owner, POINT { x, y }, (card_w, card_h), |mem, buf| {
            fill_alpha_rect(buf, (card_w, card_h), full, [0x0d, 0x16, 0x18], 246);
            stroke_alpha_rect(buf, (card_w, card_h), full, border, YELLOW_RGB, 250);
            let pad = dip_px(6, dpi);
            let header_h = dip_px(22, dpi);
            let thumb_box = RECT {
                left: pad,
                top: pad + header_h,
                right: (card_w - pad).max(pad + 4),
                bottom: (card_h - pad).max(pad + header_h + 4),
            };
            blit_thumbnail_opaque(buf, (card_w, card_h), thumb_box, image);
            draw_uid_badge(mem, buf, (card_w, card_h), uid, Some(label), dpi);
        })
    }
}

impl Drop for YellowHighlightOverlay {
    fn drop(&mut self) {
        let h = self.route.hwnd.replace(HWND::default());
        if !h.is_invalid() {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
    }
}

unsafe extern "system" fn highlight_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const HighlightRoute;
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !ptr.is_null() {
            (*ptr).hwnd.set(HWND::default());
            drop(Rc::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
