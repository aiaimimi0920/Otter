//! CaptureHistory Win32 class registration and message routing.
use super::{drag, draw, grid, grid_nav, layout, search, State};
use crate::desktop::{modal_shell, strip_theme};
use crate::win_prelude::windowsandmessaging::*;
use neuro_mini_ui::theme::Graphite;
use std::sync::OnceLock;
use windows::core::{w, Error, Result, HRESULT};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{SetWindowTheme, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

unsafe fn refresh_theme(hwnd: HWND) {
    let scheme = match strip_theme::current() {
        Graphite::Dark => w!("DarkMode_Explorer"),
        Graphite::Light => w!("Explorer"),
    };
    // Changing the optional system skin must not re-create the EDIT, resend its
    // text, or run EN_CHANGE (which is the user's explicit filter reset).
    let _ = SetWindowTheme(hwnd, scheme, None);
    if let Ok(edit) = GetDlgItem(Some(hwnd), search::ID as i32) {
        let _ = SetWindowTheme(edit, scheme, None);
    }
}

pub(super) unsafe fn style_frame(hwnd: HWND) -> Result<()> {
    // Keep Capture History capturable so users can screenshot Otter's own workspace UI.
    strip_theme::modeless::attach_with_refresh(hwnd, refresh_theme)?;
    modal_shell::apply_dark_frame(hwnd);
    let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), None);
    let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), None);
    let _ = SetWindowPos(
        hwnd,
        None,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
    );
    Ok(())
}

pub(super) unsafe fn register() -> Result<()> {
    static REGISTERED: OnceLock<std::result::Result<(), HRESULT>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            (|| -> Result<()> {
                if RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
                    hCursor: LoadCursorW(None, IDC_ARROW)?,
                    lpszClassName: w!("Otter.Native.CaptureHistory"),
                    ..Default::default()
                }) == 0
                {
                    return Err(Error::from_win32());
                }
                Ok(())
            })()
            .map_err(|error| error.code())
        })
        .map_err(Error::from_hresult)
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
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_CLOSE => {
            drag::cancel(hwnd, state);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        WM_DPICHANGED => {
            let rect = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            draw::apply_search_font(hwnd, state);
            let _ = layout::resize(hwnd, state);
        }
        WM_SIZE => {
            let _ = layout::resize(hwnd, state);
        }
        WM_VSCROLL | WM_MOUSEWHEEL => scroll(hwnd, state, msg, wp),
        WM_MOUSEMOVE => grid::on_mouse_move(hwnd, state, lp),
        WM_MOUSELEAVE => grid::on_mouse_leave(hwnd, state),
        WM_LBUTTONDOWN => grid::on_lbutton_down(hwnd, state, lp),
        WM_LBUTTONUP => grid::on_lbutton_up(hwnd, state, lp),
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            grid::cancel_pointer(hwnd, state);
            drag::cancel(hwnd, state);
        }
        WM_TIMER if wp.0 == drag::DRAG_TIMER => drag::poll(hwnd, state),
        WM_KEYDOWN => {
            if drag::on_key(state, wp) {
                return LRESULT(0);
            }
            if !grid_nav::key_down(hwnd, state, wp) {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
        }
        WM_PAINT => draw::paint(hwnd, state),
        WM_PRINTCLIENT if wp.0 != 0 => draw::render_to_dc(hwnd, state, HDC(wp.0 as _)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            if let Some(brush) = modal_shell::handle_chrome(hwnd, msg, wp, lp, &[], None) {
                return LRESULT(brush);
            }
        }
        WM_COMMAND => {
            let id = wp.0 & 0xffff;
            let code = (wp.0 >> 16) as u32;
            let child = HWND(lp.0 as *mut _);
            if id == search::ID && GetDlgItem(Some(hwnd), id as i32).ok() == Some(child) {
                if code == EN_SETFOCUS {
                    state.grid.borrow_mut().focus = grid::Focus::Search;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else if code == EN_KILLFOCUS {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else if code == EN_CHANGE {
                    search::refresh(hwnd, state);
                    state.scroll.set(0);
                    grid_nav::reconcile(state);
                    let _ = layout::clamp_and_invalidate(hwnd, state);
                }
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

pub(super) unsafe fn translate(hwnd: HWND, state: &State, message: &MSG) -> bool {
    if (message.hwnd != hwnd && !IsChild(hwnd, message.hwnd).as_bool())
        || message.message != WM_KEYDOWN
        || crate::native_menu::cascade::side_edit::composing(message.hwnd)
    {
        return false;
    }
    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
    if message.wParam.0 == VK_ESCAPE.0 as usize || (ctrl && message.wParam.0 == b'H' as usize) {
        return grid_nav::key_down(hwnd, state, message.wParam);
    }
    (message.hwnd == hwnd || message.wParam.0 == VK_TAB.0 as usize)
        && grid_nav::key_down(hwnd, state, message.wParam)
}

unsafe fn scroll(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) {
    let Ok(metrics) = layout::Metrics::compute(hwnd, state) else {
        return;
    };
    let current = state.scroll.get();
    let step = metrics.scale(68);
    let page = (metrics.footer_top - metrics.header_bottom).max(step);
    let next = if msg == WM_MOUSEWHEEL {
        let delta = state.wheel_delta.get() + i32::from((wp.0 >> 16) as i16);
        state.wheel_delta.set(delta % 120);
        current.saturating_sub((delta / 120) * step)
    } else {
        match wp.0 as u16 as i32 {
            0 => current.saturating_sub(metrics.scale(34)),
            1 => current.saturating_add(metrics.scale(34)),
            2 => current.saturating_sub(page),
            3 => current.saturating_add(page),
            6 => 0,
            7 => metrics.max_scroll,
            _ => current,
        }
    }
    .clamp(0, metrics.max_scroll);
    if next != current {
        state.scroll.set(next);
        let dirty = (!grid::clear_hover(state)).then_some(&metrics.viewport as *const RECT);
        let _ = InvalidateRect(Some(hwnd), dirty, false);
    }
}
