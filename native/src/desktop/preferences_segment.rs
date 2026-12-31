//! One track and selected face for both custom hit targets and native theme radio buttons.
use super::*;
use neuro_mini_ui::form::Form;
use std::cell::Cell;
use windows::core::{Error, Result};
use windows::Win32::UI::Controls::{BST_CHECKED, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowTextW, SendMessageW, BM_GETCHECK, BM_GETSTATE, BST_PUSHED, PRF_CLIENT,
    WM_KILLFOCUS, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT, WM_PRINT, WM_PRINTCLIENT,
};

pub(in super::super) fn segment_ink(active: bool) -> u32 {
    if active {
        SEGMENT_INK
    } else {
        MUTED
    }
}

pub(in super::super) fn sheet_ink(selected: bool, hot: bool) -> u32 {
    if !selected && hot {
        TEXT
    } else {
        segment_ink(selected)
    }
}

pub(in super::super) unsafe fn draw_segment_track(rt: &ID2D1DCRenderTarget, rc: RECT, dpi: u32) {
    fill_stroke_rr(rt, rc, pxf(dpi, 6.0), PANEL_SUB, LINE, pxf(dpi, 1.0));
}

fn inset(rc: RECT, dpi: u32) -> RECT {
    let pad = px(dpi, 2);
    RECT {
        left: rc.left + pad,
        right: rc.right - pad,
        top: rc.top + pad,
        bottom: rc.bottom - pad,
    }
}

pub(super) unsafe fn draw(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    active: bool,
    hot: bool,
    disabled: bool,
    dpi: u32,
) {
    if !disabled && (active || hot) {
        let fill = if active { SEGMENT_ON } else { CONTROL_HOVER };
        fill_rr(rt, inset(rc, dpi), pxf(dpi, 4.0), fill);
    }
}

struct ThemeSegment {
    form: Form,
    index: usize,
    hot: Cell<bool>,
}

const HOOK: usize = 0x4f53;

// Install exactly once on each form radio. Keep the native automatic checks, keyboard
// navigation, hover tracking, invalidation and accessible names; only replace the pixels.
pub(in super::super) unsafe fn install_theme_segment(
    hwnd: HWND,
    form: &Form,
    index: usize,
) -> Result<()> {
    let data = Box::into_raw(Box::new(ThemeSegment {
        form: form.clone(),
        index,
        hot: Cell::new(false),
    }));
    if let Err(e) = SetWindowSubclass(hwnd, Some(procedure), HOOK, data as usize).ok() {
        drop(Box::from_raw(data));
        return Err(e);
    }
    Ok(())
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    pointer: usize,
) -> LRESULT {
    let data = pointer as *mut ThemeSegment;
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(procedure), HOOK);
            drop(Box::from_raw(data));
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_KILLFOCUS => (*data).hot.set(msg == WM_MOUSEMOVE),
        WM_PRINT if lp.0 & PRF_CLIENT as isize == 0 => return LRESULT(0),
        WM_PAINT | WM_PRINTCLIENT | WM_PRINT => {
            // Do not borrow the HWND-owned binding across synchronous window messages.
            let (form, index, hot) = ((*data).form.clone(), (*data).index, (*data).hot.get());
            let mut ps = PAINTSTRUCT::default();
            let dc = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                HDC(wp.0 as _)
            };
            if let Err(e) = paint(hwnd, dc, &form, index, hot) {
                eprintln!("preferences theme segment: {e}");
                // The underlying form skin can still render if the shared D2D target fails.
                DefSubclassProc(
                    hwnd,
                    WM_PRINTCLIENT,
                    WPARAM(dc.0 as usize),
                    LPARAM(PRF_CLIENT as isize),
                );
            }
            if msg == WM_PAINT {
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        _ => (),
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn paint(hwnd: HWND, dc: HDC, form: &Form, index: usize, hot: bool) -> Result<()> {
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds)?;
    if bounds.right <= 0 || bounds.bottom <= 0 {
        return Ok(());
    }
    let mut text = [0u16; 513];
    let len = GetWindowTextW(hwnd, &mut text) as usize;
    let label = String::from_utf16_lossy(&text[..len]);
    let active = SendMessageW(hwnd, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize;
    let hot = hot || SendMessageW(hwnd, BM_GETSTATE, None, None).0 as u32 & BST_PUSHED != 0;
    let disabled = !IsWindowEnabled(hwnd).as_bool();
    let focused = GetFocus() == hwnd;
    let _scope = Frame::page(form.theme());
    let dpi = form.dpi();
    // Each HWND paints a slice of one track. Extend the inner edges beyond the clip so
    // that neither a vertical seam nor a rounded corner appears between radio buttons.
    let bleed = px(dpi, 12);
    let track = RECT {
        left: if index == 0 { 0 } else { -bleed },
        right: if index == 2 {
            bounds.right
        } else {
            bounds.right + bleed
        },
        ..bounds
    };
    neuro_mini_ui::paint_batch::window(hwnd, dc, |mem| {
        let mut result = Err(Error::from(E_FAIL));
        crate::desktop::pin_layer_tree_paint::with_d2d(|rt| {
            result = rt.BindDC(mem, &bounds);
            if result.is_err() {
                return;
            }
            rt.BeginDraw();
            fill_rect(rt, bounds, PANEL);
            draw_segment_track(rt, track, dpi);
            draw_button_chrome(rt, bounds, BtnKind::Segment(active), hot, disabled, dpi);
            if focused && !disabled {
                let edge = if active { SIGNAL } else { focus_color() };
                stroke_rr(rt, inset(bounds, dpi), pxf(dpi, 4.0), edge, pxf(dpi, 1.0));
            }
            result = rt.EndDraw(None, None);
        });
        result?;
        let ink = if disabled {
            DISABLED
        } else {
            segment_ink(active)
        };
        draw_text(
            mem,
            form.body_font().handle(),
            bounds,
            &label,
            ink,
            DT_CENTER,
        );
        Ok(())
    })
}
