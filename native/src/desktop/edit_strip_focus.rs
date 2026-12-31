//! Editing belongs to one pin at a time; its peers remain open and clickable.
use super::*;
use crate::desktop::{self, pin_border_style::Accent};
use std::cell::Cell;
use windows::Win32::Graphics::Gdi::{
    FillRect, GetDC, GetStockObject, InvalidateRect, ReleaseDC, SetDCBrushColor, DC_BRUSH, HBRUSH,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

// Only UI-thread HWNDs; retire them on NCDESTROY. No borrowed application pointer
// crosses a native window call or persists on an owned window.
thread_local! {
    static ACTIVE:Cell<HWND>=Cell::default();
}

pub(in crate::desktop::tool_panel) unsafe fn close(owner: HWND, state: &State) {
    if state.lifetime.owns(owner)
        && !state.session_end.paused()
        && !state.group_locked.get()
        && !state.group_hidden.get()
        && desktop::capture_input::exclusive_available(state)
    {
        if let Err(error) = desktop::edit_mode::toolbar_mode(owner, state, false) {
            eprintln!("native-edit-strip-close: {error}");
            return;
        }
        let _ = ShowWindow(state.tool_panel.get(), SW_HIDE);
        desktop::pin_ai_spatial::follow(owner, state);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(owner));
    }
}

unsafe fn with_document<T>(host: HWND, read: impl FnOnce(&State) -> T) -> Option<T> {
    if host.is_invalid()
        || GetClassLongPtrW(host, GCLP_WNDPROC)
            != desktop::procedure::window_proc as *const () as usize
        || !desktop::host_lifetime::owns(host)
    {
        return None;
    }
    Some(read(
        &*(GetWindowLongPtrW(host, GWLP_USERDATA) as *const State),
    ))
}

pub(in crate::desktop) unsafe fn accent(host: HWND) -> Accent {
    with_document(host, |state| {
        let Ok(c) = state.canvas.try_borrow() else {
            return Accent::Idle;
        };
        if c.live_pin {
            return Accent::Live;
        }
        if c.minified.is_some() {
            return Accent::Idle;
        }
        drop(c);
        if state.pin_locked.get() || state.group_locked.get() || state.click.active() {
            return Accent::Idle;
        }
        // Selection belongs to the pin. Ctrl+E only changes tool visibility.
        if ACTIVE.get() == host || desktop::application::chrome::multi_selected(&state.chrome, host)
        {
            Accent::Editing
        } else {
            Accent::Idle
        }
    })
    .unwrap_or(Accent::Live)
}

pub(in crate::desktop) unsafe fn sync(host: HWND) {
    if let Some(panel) = with_document(host, |s| {
        let panel = s.tool_panel.get();
        desktop::application::chrome::refresh_accent(&s.chrome, host);
        // Parked pins own the ring inside the composite. The masked host has an
        // empty region, so simple invalidation may never deliver a paint.
        if desktop::pin_window::stationary::active(s) {
            let _ = PostMessageW(Some(host), WM_PAINT, WPARAM(0), LPARAM(0));
        }
        panel
    }) {
        if neuro_mini_ui::owner(panel) == Some(host) && IsWindowVisible(panel).as_bool() {
            let _ = InvalidateRect(Some(panel), None, false);
        }
    }
}

unsafe fn select(host: HWND) {
    let old = ACTIVE.replace(host);
    if old != host {
        sync(old);
        sync(host);
    }
}

pub(super) unsafe fn activate(host: HWND) {
    if !IsWindowVisible(host).as_bool() {
        return;
    }
    // The click is on our owned nonactivating strip, not a global focus request.
    select(host);
    if GetForegroundWindow() != host {
        let _ = SetForegroundWindow(host);
    }
    if GetForegroundWindow() == host
        && with_document(host, |s| {
            s.inline_text
                .try_borrow()
                .is_ok_and(|session| session.is_none())
        }) == Some(true)
    {
        let _ = SetFocus(Some(host));
    }
}

pub(in crate::desktop) unsafe fn observe(host: HWND, msg: u32, wp: WPARAM) {
    match msg {
        WM_ACTIVATE if wp.0 as u16 != WA_INACTIVE as u16 => select(host),
        WM_ACTIVATE if ACTIVE.get() == host => select(HWND::default()),
        WM_ACTIVATEAPP if wp.0 == 0 && ACTIVE.get() == host => select(HWND::default()),
        WM_LBUTTONDOWN | WM_NCLBUTTONDOWN | WM_SETFOCUS => select(host),
        WM_NCDESTROY => {
            if ACTIVE.get() == host {
                ACTIVE.set(HWND::default());
            }
        }
        _ => {}
    }
}

pub(super) unsafe fn attach(panel: HWND, host: HWND) -> Result<()> {
    SetWindowSubclass(panel, Some(procedure), 1, host.0 as usize).ok()?;
    Ok(())
}

unsafe extern "system" fn procedure(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let host = HWND(data as *mut _);
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(procedure), id);
        }
        WM_SHOWWINDOW
            if wp.0 != 0 && (ACTIVE.get().is_invalid() || GetForegroundWindow() == host) =>
        {
            select(host)
        }
        _ => {}
    }
    let result = DefSubclassProc(h, msg, wp, lp);
    match msg {
        WM_PAINT if host != ACTIVE.get() => anchor(h, host),
        WM_WINDOWPOSCHANGED if lp.0 != 0 => {
            let flags = (*(lp.0 as *const WINDOWPOS)).flags;
            if flags.contains(SWP_SHOWWINDOW) || flags.contains(SWP_HIDEWINDOW) {
                sync(host);
            }
        }
        _ => {}
    }
    result
}

/// Project the owner's center onto the nearest free strip gutter, even when
/// the work area forces the toolbar away from the pin's left edge.
unsafe fn anchor(panel: HWND, host: HWND) {
    let (mut p, mut h) = (RECT::default(), RECT::default());
    if GetWindowRect(panel, &mut p).is_err() || GetWindowRect(host, &mut h).is_err() {
        return;
    }
    let dc = GetDC(Some(panel));
    if dc.is_invalid() {
        return;
    }
    let depth = (windows::Win32::UI::HiDpi::GetDpiForWindow(panel) / 24).clamp(3, 16) as i32;
    let x = (h.left + (h.right - h.left) / 2 - p.left)
        .clamp(2 * depth, (p.right - p.left - 2 * depth).max(2 * depth));
    let above = h.top + h.bottom < p.top + p.bottom;
    let old = SetDCBrushColor(dc, COLORREF(0x38ffd9));
    for i in 0..depth {
        let y = if above {
            i + 1
        } else {
            p.bottom - p.top - 2 - i
        };
        FillRect(
            dc,
            &RECT {
                left: x - i,
                top: y,
                right: x + i + 1,
                bottom: y + 1,
            },
            HBRUSH(GetStockObject(DC_BRUSH).0),
        );
    }
    SetDCBrushColor(dc, old);
    ReleaseDC(Some(panel), dc);
}
