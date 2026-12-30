//! Editing belongs to one pin at a time; its peers remain open and clickable.
use super::*;
use crate::desktop::{self, pin_border_style::Accent};
use std::cell::Cell;
use windows::Win32::{
    Graphics::Gdi::*,
    UI::{
        Controls::WM_MOUSELEAVE,
        Input::KeyboardAndMouse::{
            SetFocus, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

// Only UI-thread HWNDs; retire them on NCDESTROY. No borrowed application pointer
// crosses a native window call or persists on an owned window.
thread_local! {
    static ACTIVE:Cell<HWND>=Cell::default();
    static HOVER:Cell<HWND>=Cell::default();
    static STRIP_HOVER:Cell<HWND>=Cell::default();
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
        if ACTIVE.get() == host && IsWindowVisible(state.tool_panel.get()).as_bool() {
            Accent::Editing
        } else if HOVER.get() == host {
            Accent::Hover
        } else {
            Accent::Idle
        }
    })
    .unwrap_or(Accent::Live)
}

unsafe fn sync(host: HWND) {
    if let Some(panel) = with_document(host, |s| {
        let panel = s.tool_panel.get();
        desktop::application::chrome::refresh_accent(&s.chrome, host);
        panel
    }) {
        if neuro_mini_ui::owner(panel) == Some(host) && IsWindowVisible(panel).as_bool() {
            opacity(panel, host);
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

unsafe fn track(hwnd: HWND, nc: bool) -> bool {
    TrackMouseEvent(&mut TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: if nc {
            TME_LEAVE | TME_NONCLIENT
        } else {
            TME_LEAVE
        },
        hwndTrack: hwnd,
        ..Default::default()
    })
    .is_ok()
}

pub(in crate::desktop) unsafe fn observe(host: HWND, state: &State, msg: u32, wp: WPARAM) {
    if msg != WM_NCDESTROY && state.tool_panel.get().is_invalid() {
        return;
    }
    match msg {
        WM_ACTIVATE if wp.0 as u16 != WA_INACTIVE as u16 => select(host),
        WM_LBUTTONDOWN | WM_NCLBUTTONDOWN | WM_SETFOCUS => select(host),
        WM_MOUSEMOVE | WM_NCMOUSEMOVE
            if HOVER.get() != host && track(host, msg == WM_NCMOUSEMOVE) =>
        {
            let old = HOVER.replace(host);
            sync(old);
            sync(host);
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE if HOVER.get() == host => {
            HOVER.set(HWND::default());
            sync(host);
        }
        WM_NCDESTROY => {
            if ACTIVE.get() == host {
                ACTIVE.set(HWND::default());
            }
            if HOVER.get() == host {
                HOVER.set(HWND::default());
            }
        }
        _ => {}
    }
}

pub(super) unsafe fn attach(panel: HWND, host: HWND) -> Result<()> {
    SetWindowSubclass(panel, Some(procedure), 1, host.0 as usize).ok()?;
    Ok(())
}

pub(in crate::desktop) unsafe fn attach_buttons(panel: HWND) -> Result<()> {
    let mut next = GetWindow(panel, GW_CHILD);
    while let Ok(child) = next {
        SetWindowSubclass(child, Some(procedure), 2, panel.0 as usize).ok()?;
        next = GetWindow(child, GW_HWNDNEXT);
    }
    Ok(())
}

unsafe fn opacity(panel: HWND, host: HWND) {
    let alpha = if ACTIVE.get() == host || STRIP_HOVER.get() == panel {
        255
    } else {
        115
    };
    let ex = GetWindowLongPtrW(panel, GWL_EXSTYLE);
    if ex & WS_EX_LAYERED.0 as isize == 0 {
        SetWindowLongPtrW(panel, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
    }
    if let Err(e) = SetLayeredWindowAttributes(panel, COLORREF(0), alpha, LWA_ALPHA) {
        SetWindowLongPtrW(panel, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
        eprintln!("native-strip-opacity: {e}");
    }
}

unsafe extern "system" fn procedure(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let panel = if id == 1 { h } else { HWND(data as *mut _) };
    let host = if id == 1 {
        HWND(data as *mut _)
    } else {
        GetWindow(panel, GW_OWNER).unwrap_or_default()
    };
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(procedure), id);
            if h == panel && STRIP_HOVER.get() == panel {
                STRIP_HOVER.set(HWND::default());
            }
        }
        WM_MOUSEMOVE if track(h, false) && STRIP_HOVER.get() != panel => {
            STRIP_HOVER.set(panel);
            opacity(panel, host);
        }
        WM_MOUSELEAVE if STRIP_HOVER.get() == panel => {
            let mut rect = RECT::default();
            let mut point = POINT::default();
            if GetWindowRect(panel, &mut rect).is_err()
                || GetCursorPos(&mut point).is_err()
                || !PtInRect(&rect, point).as_bool()
            {
                STRIP_HOVER.set(HWND::default());
                opacity(panel, host);
            }
        }
        WM_SHOWWINDOW if h == panel => {
            if wp.0 != 0 {
                if ACTIVE.get().is_invalid() || GetForegroundWindow() == host {
                    select(host);
                }
                opacity(panel, host);
            } else if STRIP_HOVER.get() == panel {
                STRIP_HOVER.set(HWND::default());
            }
        }
        _ => {}
    }
    let result = DefSubclassProc(h, msg, wp, lp);
    if h == panel {
        match msg {
            WM_PAINT if host != ACTIVE.get() => anchor(panel, host),
            WM_WINDOWPOSCHANGED if lp.0 != 0 => {
                let flags = (*(lp.0 as *const WINDOWPOS)).flags;
                if flags.contains(SWP_SHOWWINDOW) || flags.contains(SWP_HIDEWINDOW) {
                    sync(host);
                }
            }
            _ => {}
        }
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
