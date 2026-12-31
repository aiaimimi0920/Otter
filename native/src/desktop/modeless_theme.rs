//! Track top-level HWNDs (including nested modal loops) for applied appearance changes.
//! Layered surfaces which require UpdateLayeredWindow repaint separately.
use crate::desktop::modal_shell;
use std::cell::RefCell;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, GetWindowLongW, ES_MULTILINE, GWL_STYLE, WM_NCDESTROY, WM_SETTINGCHANGE,
    WM_THEMECHANGED,
};

type Refresh = unsafe fn(HWND);
thread_local! {
    static ROOTS: RefCell<Vec<(HWND, Refresh)>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::desktop) fn tracks(h: HWND) -> bool {
    ROOTS.with_borrow(|all| all.iter().any(|(root, _)| *root == h))
}

// Retire the entry even when a window clears its user data before DestroyWindow.
unsafe extern "system" fn lifetime(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        ROOTS.with_borrow_mut(|all| all.retain(|(root, _)| *root != h));
        modal_shell::unbind_profile(h);
        let _ = RemoveWindowSubclass(h, Some(lifetime), id);
    } else if matches!(msg, WM_THEMECHANGED | WM_SETTINGCHANGE) {
        super::system_changed();
    }
    DefSubclassProc(h, msg, wp, lp)
}

pub(in crate::desktop) unsafe fn attach(h: HWND) -> Result<()> {
    attach_with_refresh(h, |_| {})
}

/// Native non-client parts such as scrollbars need their own theme on a live switch.
pub(in crate::desktop) unsafe fn attach_with_refresh(h: HWND, refresh: Refresh) -> Result<()> {
    if tracks(h) {
        return Ok(());
    }
    modal_shell::bind_live(h)?;
    if let Err(err) = SetWindowSubclass(h, Some(lifetime), 1, 0).ok() {
        modal_shell::unbind_profile(h);
        return Err(err);
    }
    ROOTS.with_borrow_mut(|all| all.push((h, refresh)));
    refresh(h);
    Ok(())
}

/// Live dialogs share the applied theme, never a preferences draft. Only the
/// single-document case needs native scroll chrome and multiline insets.
pub(in crate::desktop) unsafe fn install_live(
    h: HWND,
    edits: &[i32],
    combos: &[i32],
    buttons: &[i32],
) -> Result<()> {
    if let &[id] = edits {
        let edit = GetDlgItem(Some(h), id)?;
        if GetWindowLongW(edit, GWL_STYLE) as u32 & ES_MULTILINE as u32 != 0 {
            attach_with_refresh(h, refresh_document)?;
            modal_shell::install(h, &[], combos, buttons)?;
            return modal_shell::field::install_document(edit);
        }
    }
    attach(h)?;
    modal_shell::install(h, edits, combos, buttons)
}

unsafe fn refresh_document(h: HWND) {
    use windows::{core::w, Win32::UI::WindowsAndMessaging::FindWindowExW};
    if let Ok(edit) = FindWindowExW(Some(h), None, w!("EDIT"), None) {
        crate::desktop::surface_control_colors::scrollbar(edit);
    }
}

pub(super) fn refresh() {
    // DWM may re-enter window code. Never hold the list across a Win32 call.
    for (h, update) in ROOTS.with_borrow(Clone::clone) {
        if tracks(h) {
            unsafe {
                modal_shell::refresh_frame(h);
                if tracks(h) {
                    update(h);
                }
                if tracks(h) {
                    let _ = RedrawWindow(
                        Some(h),
                        None,
                        None,
                        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME,
                    );
                }
            }
        }
    }
}
