//! Standalone Direct2D dropdown menu (`Otter.PrefsDropdown`) anchored beneath any
//! Preferences Select control, matching Loom's `@neuro/ui` popover aesthetic with keyboard and
//! click-outside dismissal.
use super::{
    pin_layer_tree_paint::with_d2d,
    preferences_theme::{
        draw_check, draw_text, fill_rect, fill_rr, fill_stroke_rr, px, pxf, Fonts, CONTROL_HOVER,
        LINE, PANEL, SIGNAL, SIGNAL_LINE, SIGNAL_SOFT, TEXT,
    },
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{cell::Cell, sync::Once};
use windows::core::{w, BOOL};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const CLASS: windows::core::PCWSTR = w!("Otter.PrefsDropdown");
static REGISTER: Once = Once::new();
#[cfg(test)]
thread_local! {
    pub(super) static ON_OPEN: std::cell::Cell<Option<fn(HWND, u32, neuro_mini_ui::theme::Graphite)>>
        = const { std::cell::Cell::new(None) };
}

struct PopupState {
    form: neuro_mini_ui::form::Form,
    items: Vec<String>,
    selected: usize,
    hover: Cell<Option<usize>>,
    fonts: Fonts,
    dpi: u32,
    pressed_inside: Cell<bool>,
    chosen: Cell<Option<usize>>,
    done: Cell<bool>,
}

impl PopupState {
    fn row_h(&self) -> i32 {
        px(self.dpi, 30)
    }

    fn pad(&self) -> i32 {
        px(self.dpi, 5)
    }

    fn hit(&self, y: i32) -> Option<usize> {
        let rel = y - self.pad();
        if rel < 0 {
            return None;
        }
        let idx = (rel / self.row_h().max(1)) as usize;
        (idx < self.items.len()).then_some(idx)
    }
}

fn point_in_rect(pt: POINT, rc: RECT) -> bool {
    pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
}

pub(super) unsafe fn choose(
    owner: HWND,
    anchor_screen: RECT,
    items: &[String],
    selected: usize,
    form: neuro_mini_ui::form::Form,
    active: &std::cell::Cell<bool>,
    deferred: &mut Option<MSG>,
) -> Option<usize> {
    if items.is_empty() || !active.get() {
        return None;
    }
    register_class();
    let dpi = form.dpi();
    let state = Box::new(PopupState {
        form,
        items: items.to_vec(),
        selected: selected.min(items.len() - 1),
        hover: Cell::new(Some(selected.min(items.len() - 1))),
        fonts: Fonts::create(dpi),
        dpi,
        pressed_inside: Cell::new(false),
        chosen: Cell::new(None),
        done: Cell::new(false),
    });
    let pad = state.pad();
    let row_h = state.row_h();
    let h = pad * 2 + row_h * items.len() as i32;
    let w = (anchor_screen.right - anchor_screen.left).max(px(dpi, 120));
    let mut work = RECT {
        left: 0,
        top: 0,
        right: GetSystemMetrics(SM_CXSCREEN).max(w),
        bottom: GetSystemMetrics(SM_CYSCREEN).max(h),
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = MonitorFromRect(&anchor_screen, MONITOR_DEFAULTTONEAREST);
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        work = mi.rcWork;
    }
    let gap = px(dpi, 4);
    let x = anchor_screen
        .left
        .clamp(work.left + gap, (work.right - w - gap).max(work.left + gap));
    let y = if anchor_screen.bottom + gap + h <= work.bottom - gap {
        anchor_screen.bottom + gap
    } else {
        (anchor_screen.top - gap - h).max(work.top + gap)
    };

    let raw = std::ptr::from_ref(&*state);
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        CLASS,
        w!(""),
        WS_POPUP | WS_CLIPSIBLINGS,
        x,
        y,
        w,
        h,
        Some(owner),
        None,
        None,
        Some(raw.cast()),
    ) else {
        return None;
    };
    // Keep Preferences dropdown menus capturable alongside PreferencesWindow.
    let dark: BOOL = (state.form.theme() == neuro_mini_ui::theme::Graphite::Dark).into();
    let corner = DWMWCP_ROUND.0 as u32;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&dark as *const BOOL).cast(),
        size_of::<BOOL>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    // A no-activate popup is not itself the foreground window. Dismiss on
    // owner deactivation even when another process receives the mouse event.
    if SetTimer(Some(hwnd), 1, 100, None) == 0 {
        let _ = DestroyWindow(hwnd);
        return None;
    }
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    #[cfg(test)]
    if let Some(sample) = ON_OPEN.take() {
        sample(hwnd, dpi, state.form.theme());
    }
    let mut msg = MSG::default();
    while active.get() && !state.done.get() && IsWindow(Some(hwnd)).as_bool() {
        let res = GetMessageW(&mut msg, None, 0, 0);
        if res.0 <= 0 {
            if res.0 == 0 {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break;
        }
        if !active.get() || state.done.get() {
            if msg.hwnd != hwnd {
                *deferred = Some(msg);
            }
            break;
        }
        match msg.message {
            WM_TIMER if msg.hwnd == hwnd && msg.wParam.0 == 1 => {
                if GetForegroundWindow() != owner {
                    break;
                }
                continue;
            }
            WM_NULL if msg.hwnd == hwnd => continue,
            WM_KEYDOWN if msg.hwnd == owner || IsChild(owner, msg.hwnd).as_bool() => {
                SendMessageW(hwnd, WM_KEYDOWN, Some(msg.wParam), Some(msg.lParam));
                continue;
            }
            WM_CLOSE if msg.hwnd == owner => {
                *deferred = Some(msg);
                break;
            }
            WM_MOUSEWHEEL
                if msg.hwnd == hwnd || msg.hwnd == owner || IsChild(owner, msg.hwnd).as_bool() =>
            {
                let key = if (msg.wParam.0 >> 16) as i16 > 0 {
                    VK_UP
                } else {
                    VK_DOWN
                };
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(key.0 as usize)), None);
                continue;
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN | WM_MOUSEWHEEL
                if msg.hwnd != hwnd =>
            {
                // The outer modal loop dispatches this *before* the next queued mouse-up.
                // Waiting until handle_select returns also avoids recursive dropdown loops.
                *deferred = outside_click(msg, owner, anchor_screen);
                state.done.set(true);
                continue;
            }
            _ => {}
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if IsWindow(Some(hwnd)).as_bool() {
        let _ = DestroyWindow(hwnd);
    }
    state.chosen.get()
}

fn outside_click(msg: MSG, owner: HWND, anchor: RECT) -> Option<MSG> {
    let same = msg.message == WM_LBUTTONDOWN && msg.hwnd == owner && point_in_rect(msg.pt, anchor);
    (!same).then_some(msg)
}

#[test]
fn only_current_anchor_is_consumed_and_other_clicks_keep_original_message() {
    let owner = HWND(1 as _);
    let anchor = RECT {
        left: 10,
        top: 20,
        right: 100,
        bottom: 45,
    };
    let first = MSG {
        hwnd: owner,
        message: WM_LBUTTONDOWN,
        pt: POINT { x: 10, y: 20 },
        time: 42,
        ..Default::default()
    };
    assert!(outside_click(first, owner, anchor).is_none());
    for msg in [
        MSG {
            pt: POINT { x: 100, y: 20 },
            ..first
        },
        MSG {
            hwnd: HWND(2 as _),
            ..first
        },
        MSG {
            message: WM_NCLBUTTONDOWN,
            ..first
        },
    ] {
        let kept = outside_click(msg, owner, anchor).unwrap();
        assert_eq!(
            (kept.hwnd, kept.message, kept.time),
            (msg.hwnd, msg.message, 42)
        );
    }
}

unsafe fn dismiss(hwnd: HWND, state: &PopupState) {
    if !state.done.replace(true) {
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    }
}

fn register_class() {
    REGISTER.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(wnd_proc),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const PopupState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let state = &*ptr;
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            paint(hwnd, state, dc);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            paint(hwnd, state, HDC(wp.0 as _));
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCDESTROY => {
            let _ = KillTimer(Some(hwnd), 1);
            state.done.set(true);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xffff) as u32 == WA_INACTIVE {
                dismiss(hwnd, state);
            }
            return LRESULT(0);
        }
        WM_ACTIVATEAPP => {
            if wp.0 == 0 {
                dismiss(hwnd, state);
            }
            return LRESULT(0);
        }
        WM_KILLFOCUS | WM_CANCELMODE => {
            dismiss(hwnd, state);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            state.pressed_inside.set(true);
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            state.hover.set(state.hit(y));
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            let next = state.hit(y);
            if next != state.hover.replace(next) {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            state.pressed_inside.set(false);
            state.hover.set(None);
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if !state.pressed_inside.get() {
                return LRESULT(0);
            }
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            if let Some(idx) = state.hit(y) {
                state.chosen.set(Some(idx));
            }
            state.done.set(true);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                state.done.set(true);
            } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                state.chosen.set(state.hover.get().or(Some(state.selected)));
                state.done.set(true);
            } else if vk == VK_UP.0 {
                let cur = state.hover.get().unwrap_or(state.selected);
                state.hover.set(Some(if cur == 0 {
                    state.items.len() - 1
                } else {
                    cur - 1
                }));
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if vk == VK_DOWN.0 {
                let cur = state.hover.get().unwrap_or(state.selected);
                state.hover.set(Some((cur + 1) % state.items.len()));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

unsafe fn paint(hwnd: HWND, state: &PopupState, hdc: HDC) {
    let _scope = super::preferences_theme::Frame::enter(state.form.theme());
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let dpi = state.dpi;
    let pad = state.pad();
    let row_h = state.row_h();
    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        rt.BeginDraw();
        fill_rect(rt, local, PANEL);
        fill_stroke_rr(rt, local, pxf(dpi, 6.0), PANEL, LINE, pxf(dpi, 1.0));
        for i in 0..state.items.len() {
            let item_rc = RECT {
                left: pad,
                top: pad + i as i32 * row_h,
                right: w - pad,
                bottom: pad + (i as i32 + 1) * row_h,
            };
            let is_sel = i == state.selected;
            let is_hot = state.hover.get() == Some(i);
            if is_sel {
                fill_stroke_rr(
                    rt,
                    item_rc,
                    pxf(dpi, 5.0),
                    SIGNAL_SOFT,
                    SIGNAL_LINE,
                    pxf(dpi, 1.0),
                );
                draw_check(
                    rt,
                    item_rc.right as f32 - pxf(dpi, 14.0),
                    (item_rc.top + item_rc.bottom) as f32 * 0.5,
                    pxf(dpi, 4.2),
                    super::preferences_theme::focus_color(),
                    dpi,
                );
            } else if is_hot {
                fill_rr(rt, item_rc, pxf(dpi, 5.0), CONTROL_HOVER);
            }
        }
        let _ = rt.EndDraw(None, None);
    });
    let fonts = &state.fonts;
    for (i, label) in state.items.iter().enumerate() {
        let trc = RECT {
            left: pad + px(dpi, 10),
            top: pad + i as i32 * row_h,
            right: w - pad - px(dpi, 24),
            bottom: pad + (i as i32 + 1) * row_h,
        };
        draw_text(
            mem,
            if i == state.selected {
                fonts.bold
            } else {
                fonts.body
            },
            trc,
            label,
            if i == state.selected { SIGNAL } else { TEXT },
            DT_LEFT,
        );
    }
    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
}
