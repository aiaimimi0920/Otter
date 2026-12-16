//! Inline global opacity-floor lock button embedded inside the PinSettings Opacity capsule right behind the droplet icon.
use super::{OPACITY, OPACITY_LOCK};
use std::cell::Cell;
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::InvalidateRect,
        UI::{
            Controls::{
                DRAWITEMSTRUCT, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX,
                TTTOOLINFOW, WM_MOUSELEAVE,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{EnableWindow, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};
#[path = "pin_settings_opacity_lock_paint.rs"]
mod paint;

const EDIT_SUBCLASS: usize = 0x4f54_504c;
const VIEWPORT_SUBCLASS: usize = 0x4f54_504d;
const BTN_SUBCLASS: usize = 0x4f54_504e;
const LOCK_CTRL_ID: i32 = 0x4f4c;
const CACHED_EDIT: windows::core::PCWSTR = w!("Otter.PinSettings.OpacityEdit");

struct SharedHook {
    owner: Cell<HWND>,
    edit: HWND,
    button: HWND,
    tooltip: HWND,
    locked: Cell<bool>,
    hot: Cell<bool>,
}

fn px(v: i32, dpi: u32) -> i32 {
    (v * dpi.max(96) as i32 + 48) / 96
}

fn caption(locked: bool) -> &'static str {
    crate::ui_text::text(if locked {
        "pin-opacity-lock-on"
    } else {
        "pin-opacity-lock-off"
    })
}

pub(super) unsafe fn sync(root: HWND, owner: HWND, locked: bool, enabled: bool) {
    let cached = HWND(GetPropW(root, CACHED_EDIT).0);
    let mut found = if !cached.is_invalid()
        && IsChild(root, cached).as_bool()
        && GetDlgCtrlID(cached) == i32::from(OPACITY) * 4
    {
        cached
    } else {
        HWND::default()
    };
    unsafe extern "system" fn find_opacity_edit(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        if GetDlgCtrlID(hwnd) == i32::from(OPACITY) * 4 {
            *(data.0 as *mut HWND) = hwnd;
            return false.into();
        }
        true.into()
    }
    if found.is_invalid() {
        let _ = EnumChildWindows(
            Some(root),
            Some(find_opacity_edit),
            LPARAM(&mut found as *mut _ as isize),
        );
        if !found.is_invalid() {
            let _ = SetPropW(root, CACHED_EDIT, Some(HANDLE(found.0)));
        }
    }
    if found.is_invalid() || !IsWindow(Some(found)).as_bool() {
        return;
    }
    let Ok(viewport) = GetParent(found) else {
        return;
    };
    let mut existing = 0usize;
    if GetWindowSubclass(found, Some(edit_proc), EDIT_SUBCLASS, Some(&mut existing)).as_bool()
        && existing != 0
    {
        let hook = &*(existing as *const SharedHook);
        hook.owner.set(owner);
        let changed = hook.locked.replace(locked) != locked;
        let _ = EnableWindow(hook.button, enabled);
        if changed {
            update_tooltip(hook.tooltip, hook.button, caption(locked));
            let _ = InvalidateRect(Some(hook.button), None, false);
        }
        place_pair(found, viewport, hook.button);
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
    let tooltip = create_tooltip(root, button, caption(locked));
    let shared = std::rc::Rc::new(SharedHook {
        owner: Cell::new(owner),
        edit: found,
        button,
        tooltip,
        locked: Cell::new(locked),
        hot: Cell::new(false),
    });
    let edit_ptr = std::rc::Rc::into_raw(shared.clone()) as usize;
    if !SetWindowSubclass(found, Some(edit_proc), EDIT_SUBCLASS, edit_ptr).as_bool() {
        drop(std::rc::Rc::from_raw(edit_ptr as *const SharedHook));
        let _ = DestroyWindow(button);
        if !tooltip.is_invalid() {
            let _ = DestroyWindow(tooltip);
        }
        return;
    }
    let vp_ptr = std::rc::Rc::into_raw(shared.clone()) as usize;
    if !SetWindowSubclass(viewport, Some(viewport_proc), VIEWPORT_SUBCLASS, vp_ptr).as_bool() {
        drop(std::rc::Rc::from_raw(vp_ptr as *const SharedHook));
    }
    let btn_ptr = std::rc::Rc::into_raw(shared) as usize;
    if !SetWindowSubclass(button, Some(button_proc), BTN_SUBCLASS, btn_ptr).as_bool() {
        drop(std::rc::Rc::from_raw(btn_ptr as *const SharedHook));
    }
    place_pair(found, viewport, button);
}

unsafe fn create_tooltip(root: HWND, button: HWND, text: &str) -> HWND {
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
    let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let info = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        uFlags: windows::Win32::UI::Controls::TTF_IDISHWND
            | windows::Win32::UI::Controls::TTF_SUBCLASS,
        hwnd: root,
        uId: button.0 as usize,
        lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
        ..Default::default()
    };
    let _ = SendMessageW(
        tip,
        TTM_ADDTOOLW,
        Some(WPARAM(0)),
        Some(LPARAM(&info as *const _ as isize)),
    );
    tip
}

unsafe fn update_tooltip(tip: HWND, button: HWND, text: &str) {
    if tip.is_invalid() || !IsWindow(Some(tip)).as_bool() {
        return;
    }
    let Ok(viewport) = GetParent(button) else {
        return;
    };
    let Ok(root) = GetParent(viewport) else {
        return;
    };
    let _ = SetWindowTextW(button, &HSTRING::from(text));
    let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let info = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        uFlags: windows::Win32::UI::Controls::TTF_IDISHWND
            | windows::Win32::UI::Controls::TTF_SUBCLASS,
        hwnd: root,
        uId: button.0 as usize,
        lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
        ..Default::default()
    };
    let _ = SendMessageW(
        tip,
        TTM_UPDATETIPTEXTW,
        Some(WPARAM(0)),
        Some(LPARAM(&info as *const _ as isize)),
    );
}

unsafe fn place_pair(edit: HWND, viewport: HWND, button: HWND) {
    if !IsWindow(Some(edit)).as_bool() || !IsWindow(Some(button)).as_bool() {
        return;
    }
    let dpi = GetDpiForWindow(edit).max(96);
    let shift = px(20, dpi);
    let base_left = px(22, dpi);
    let mut wr = RECT::default();
    if GetWindowRect(edit, &mut wr).is_err() {
        return;
    }
    let mut tl = POINT {
        x: wr.left,
        y: wr.top,
    };
    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(viewport, &mut tl);
    let viewport_left = wr.left - tl.x;
    let w = wr.right - wr.left;
    let h = wr.bottom - wr.top;
    if tl.x <= base_left + 2 && w > shift + px(16, dpi) {
        let _ = SetWindowPos(
            edit,
            None,
            tl.x + shift,
            tl.y,
            w - shift,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        tl.x += shift;
    }
    // The parent may have WM_SETREDRAW disabled. Follow the edit's own bit,
    // not its effective visibility through the temporarily invisible viewport.
    let x = (tl.x - shift).max(px(19, dpi));
    let visible = |hwnd| GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0;
    let mut button_rect = RECT::default();
    let same = GetWindowRect(button, &mut button_rect).is_ok()
        && button_rect.left == viewport_left + x
        && button_rect.top == wr.top
        && button_rect.right - button_rect.left == shift
        && button_rect.bottom - button_rect.top == h;
    if !same || visible(button) != visible(edit) {
        let show = if visible(edit) {
            SWP_SHOWWINDOW
        } else {
            SWP_HIDEWINDOW
        };
        let _ = SetWindowPos(
            button,
            None,
            x,
            tl.y,
            shift,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | show,
        );
    }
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
            let pos = &mut *(lp.0 as *mut WINDOWPOS);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let shift = px(20, dpi);
            let base_left = px(22, dpi);
            if !pos.flags.contains(SWP_NOMOVE) && pos.x <= base_left + 2 {
                pos.x += shift;
                if !pos.flags.contains(SWP_NOSIZE) && pos.cx > shift + px(16, dpi) {
                    pos.cx -= shift;
                }
            }
        }
        WM_WINDOWPOSCHANGED | WM_SHOWWINDOW => {
            let button = hook.button;
            let res = DefSubclassProc(hwnd, msg, wp, lp);
            if let Ok(vp) = GetParent(hwnd) {
                // During a page transaction the button is in the same HDWP as
                // the edit. The final sync handles any layout change.
                if GetWindowLongW(vp, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
                    place_pair(hwnd, vp, button);
                }
            }
            return res;
        }
        WM_ENABLE => {
            let _ = EnableWindow(hook.button, wp.0 != 0);
        }
        WM_NCDESTROY => {
            if let Ok(vp) = GetParent(hwnd) {
                if let Ok(root) = GetParent(vp) {
                    let _ = RemovePropW(root, CACHED_EDIT);
                }
            }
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
    ptr: usize,
) -> LRESULT {
    let hook = &*(ptr as *const SharedHook);
    match msg {
        WM_DRAWITEM if lp.0 != 0 => {
            let draw = &*(lp.0 as *const DRAWITEMSTRUCT);
            if draw.hwndItem == hook.button {
                let _ = paint::paint_lock_button(draw, hook.locked.get(), hook.hot.get());
                return LRESULT(1);
            }
        }
        WM_COMMAND
            if (wp.0 & 0xffff) == LOCK_CTRL_ID as usize
                && (wp.0 >> 16) == BN_CLICKED as usize
                && HWND(lp.0 as *mut _) == hook.button =>
        {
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
            let _ = hook.edit;
            drop(std::rc::Rc::from_raw(ptr as *const SharedHook));
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
