//! Independent opacity-floor toggle; keep its lifetime tied to the native opacity editor.
use super::{OPACITY, OPACITY_LOCK};
use crate::win_prelude::windowsandmessaging::*;
use std::cell::Cell;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
    WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
#[path = "pin_settings_opacity_lock_layout.rs"]
mod layout;
#[path = "pin_settings_opacity_lock_paint.rs"]
mod paint;

const EDIT_SUBCLASS: usize = 0x4f54_504c;
const VIEWPORT_SUBCLASS: usize = 0x4f54_504d;
const BTN_SUBCLASS: usize = 0x4f54_504e;
const LOCK_CTRL_ID: i32 = 0x4f4c;

struct SharedHook {
    owner: Cell<HWND>,
    button: HWND,
    tooltip: HWND,
    language: Cell<crate::ui_text::DisplayLanguage>,
    locked: Cell<bool>,
    hot: Cell<bool>,
}

// Install below the host chrome: it prints the viewport into its backing DC via DefSubclassProc.
pub(super) unsafe fn bind(viewport: HWND) -> windows::core::Result<()> {
    SetWindowSubclass(viewport, Some(viewport_proc), VIEWPORT_SUBCLASS, 0).ok()
}

fn caption(locked: bool) -> &'static str {
    crate::ui_text::text(if locked {
        "pin-opacity-lock-on"
    } else {
        "pin-opacity-lock-off"
    })
}

pub(super) unsafe fn sync(root: HWND, owner: HWND, locked: bool, enabled: bool) {
    let Ok(viewport) = GetWindow(root, GW_CHILD) else {
        return;
    };
    let Ok(found) = GetDlgItem(Some(viewport), i32::from(OPACITY) * 4) else {
        return;
    };
    let language = crate::ui_text::current_language();
    let mut existing = 0usize;
    if GetWindowSubclass(found, Some(edit_proc), EDIT_SUBCLASS, Some(&mut existing)).as_bool()
        && existing != 0
    {
        let hook = &*(existing as *const SharedHook);
        hook.owner.set(owner);
        let changed = hook.locked.replace(locked) != locked;
        let translated = hook.language.replace(language) != language;
        let _ = EnableWindow(hook.button, enabled);
        if translated {
            tooltip_text(root, hook.tooltip, hook.button, TTM_UPDATETIPTEXTW);
        }
        if changed || translated {
            let _ = SetWindowTextW(hook.button, &HSTRING::from(caption(locked)));
            let _ = InvalidateRect(Some(hook.button), None, false);
        }
        layout::place(found, viewport, hook.button);
        return;
    }
    let Ok(button) = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        w!("BUTTON"),
        &HSTRING::from(caption(locked)),
        WS_CHILD | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
        0,
        0,
        1,
        1,
        Some(viewport),
        Some(HMENU(LOCK_CTRL_ID as *mut _)),
        None,
        None,
    ) else {
        return;
    };
    let _ = EnableWindow(button, enabled);
    let tooltip = create_tooltip(root, button);
    let shared = std::rc::Rc::new(SharedHook {
        owner: Cell::new(owner),
        language: Cell::new(language),
        button,
        tooltip,
        locked: Cell::new(locked),
        hot: Cell::new(false),
    });
    let ptr = std::rc::Rc::as_ptr(&shared) as usize;
    if !SetWindowSubclass(button, Some(button_proc), BTN_SUBCLASS, ptr).as_bool()
        || !SetWindowSubclass(found, Some(edit_proc), EDIT_SUBCLASS, ptr).as_bool()
        || layout::install_steps(viewport).is_err()
    {
        let _ = RemoveWindowSubclass(button, Some(button_proc), BTN_SUBCLASS);
        let _ = RemoveWindowSubclass(found, Some(edit_proc), EDIT_SUBCLASS);
        if !tooltip.is_invalid() {
            let _ = DestroyWindow(tooltip);
        }
        let _ = DestroyWindow(button);
        return;
    }
    // Each child releases one reference in WM_NCDESTROY.
    let _ = std::rc::Rc::into_raw(shared.clone());
    let _ = std::rc::Rc::into_raw(shared);
    layout::arrange(found, viewport);
    layout::place(found, viewport, button);
}

unsafe fn create_tooltip(root: HWND, button: HWND) -> HWND {
    let ex = if (GetWindowLongW(root, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0 {
        WS_EX_TOPMOST
    } else {
        WINDOW_EX_STYLE::default()
    };
    let Ok(tip) = CreateWindowExW(
        ex,
        windows::Win32::UI::Controls::TOOLTIPS_CLASSW,
        w!(""),
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(root),
        None,
        None,
        None,
    ) else {
        return HWND::default();
    };
    if tooltip_text(root, tip, button, TTM_ADDTOOLW).0 == 0 {
        let _ = DestroyWindow(tip);
        return HWND::default();
    }
    tip
}

unsafe fn tooltip_text(root: HWND, tip: HWND, button: HWND, msg: u32) -> LRESULT {
    if tip.is_invalid() {
        return LRESULT(0);
    }
    let text = crate::ui_text::text("pin-opacity-lock-tooltip");
    let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let info = TTTOOLINFOW {
        cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
        uFlags: windows::Win32::UI::Controls::TTF_IDISHWND
            | windows::Win32::UI::Controls::TTF_SUBCLASS,
        hwnd: root,
        uId: button.0 as usize,
        lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
        ..Default::default()
    };
    SendMessageW(
        tip,
        msg,
        Some(WPARAM(0)),
        Some(LPARAM(&info as *const _ as isize)),
    )
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    ptr: usize,
) -> LRESULT {
    let hook = &*(ptr as *const SharedHook);
    match msg {
        WM_WINDOWPOSCHANGING if lp.0 != 0 => {
            layout::resize_edit(hwnd, &mut *(lp.0 as *mut WINDOWPOS))
        }
        WM_WINDOWPOSCHANGED | WM_SHOWWINDOW => {
            let button = hook.button;
            let res = DefSubclassProc(hwnd, msg, wp, lp);
            if let Ok(vp) = GetParent(hwnd) {
                // During a page transaction the button is in the same HDWP as
                // the edit. The final sync handles any layout change.
                if GetWindowLongW(vp, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
                    layout::place(hwnd, vp, button);
                }
            }
            return res;
        }
        WM_ENABLE => {
            let _ = EnableWindow(hook.button, wp.0 != 0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(edit_proc), EDIT_SUBCLASS);
            if IsWindow(Some(hook.button)).as_bool() {
                let _ = DestroyWindow(hook.button);
            }
            if !hook.tooltip.is_invalid() && IsWindow(Some(hook.tooltip)).as_bool() {
                let _ = DestroyWindow(hook.tooltip);
            }
            drop(std::rc::Rc::from_raw(ptr as *const SharedHook));
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    ptr: usize,
) -> LRESULT {
    let hook = &*(ptr as *const SharedHook);
    match msg {
        WM_MOUSEMOVE => {
            if !hook.hot.replace(true) {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        WM_MOUSELEAVE => {
            if hook.hot.replace(false) {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(button_proc), BTN_SUBCLASS);
            drop(std::rc::Rc::from_raw(ptr as *const SharedHook));
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe extern "system" fn viewport_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_PRINTCLIENT if wp.0 != 0 => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            layout::paint_end(hwnd, windows::Win32::Graphics::Gdi::HDC(wp.0 as *mut _));
            return result;
        }
        WM_DRAWITEM if lp.0 != 0 => {
            let draw = &*(lp.0 as *const DRAWITEMSTRUCT);
            if draw.CtlID == LOCK_CTRL_ID as u32 {
                let Some(hook) = button_hook(hwnd, draw.hwndItem) else {
                    return LRESULT(0);
                };
                let _ = paint::paint_lock_button(draw, hook.locked.get(), hook.hot.get());
                return LRESULT(1);
            }
        }
        WM_COMMAND
            if (wp.0 & 0xffff) == LOCK_CTRL_ID as usize && (wp.0 >> 16) == BN_CLICKED as usize =>
        {
            let Some(hook) = button_hook(hwnd, HWND(lp.0 as *mut _)) else {
                return LRESULT(0);
            };
            let owner = hook.owner.get();
            if !owner.is_invalid() && IsWindow(Some(owner)).as_bool() {
                let _ = PostMessageW(
                    Some(owner),
                    super::super::tool_panel::EXECUTE,
                    WPARAM(OPACITY_LOCK as usize),
                    LPARAM(neuro_mini_ui::PANEL),
                );
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(viewport_proc), VIEWPORT_SUBCLASS);
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn button_hook(viewport: HWND, button: HWND) -> Option<std::rc::Rc<SharedHook>> {
    let mut ptr = 0;
    if GetDlgItem(Some(viewport), LOCK_CTRL_ID).ok() != Some(button)
        || !GetWindowSubclass(button, Some(button_proc), BTN_SUBCLASS, Some(&mut ptr)).as_bool()
        || ptr == 0
    {
        return None;
    }
    let ptr = ptr as *const SharedHook;
    std::rc::Rc::increment_strong_count(ptr);
    Some(std::rc::Rc::from_raw(ptr))
}
