//! In-place F2 editor. A draft belongs to one document revision and layer.
use super::{actions, menu, paint, tree_proc, TreeHost, TREE_SUBCLASS};
use crate::{desktop::chrome_skin as skin, editor::DocumentStamp};
use std::{
    cell::Cell,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetStockObject, SetBkColor, SetDCBrushColor, SetTextColor, DC_BRUSH, HDC, HFONT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetDlgCtrlID, GetDlgItem, GetWindowTextLengthW, GetWindowTextW,
    IsWindowVisible, SendMessageW, ShowWindow, ES_AUTOHSCROLL, HMENU, SW_SHOWNOACTIVATE,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CANCELMODE, WM_CHAR, WM_IME_ENDCOMPOSITION,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KILLFOCUS, WM_NCDESTROY, WM_SETFONT, WS_BORDER,
    WS_CHILD,
};

const ID: i32 = 0x4f55;
const SUBCLASS: usize = 0x4f54_4c52;
const EM_SETSEL: u32 = 0x00b1;
const EM_LIMITTEXT: u32 = 0x00c5;
const UNITS: usize = 128 * 2;

struct Session {
    tree: HWND,
    layer: u64,
    original: String,
    stamp: DocumentStamp,
    font: HFONT,
    finishing: Cell<bool>,
    composing: Cell<bool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.font.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}

pub(in crate::desktop) unsafe fn is_rename_edit(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && GetDlgCtrlID(hwnd) == ID
        && GetWindowSubclass(hwnd, Some(edit_proc), SUBCLASS, None).as_bool()
}

unsafe fn editor(tree: HWND) -> Option<HWND> {
    GetDlgItem(Some(tree), ID)
        .ok()
        .filter(|&h| super::super::is_rename_edit(h))
}

pub(in crate::desktop::pin_layer_tree_view) unsafe fn active(tree: HWND) -> bool {
    editor(tree).is_some()
}

pub(in crate::desktop::pin_layer_tree_view) unsafe fn dismiss(tree: HWND) {
    if let Some(edit) = editor(tree) {
        SendMessageW(edit, WM_CANCELMODE, None, None);
    }
}

pub(super) unsafe fn colors(wp: WPARAM) -> LRESULT {
    let dc = HDC(wp.0 as *mut _);
    let bg = paint::gdi_rgb(skin::field());
    SetTextColor(dc, paint::gdi_rgb(skin::text()));
    SetBkColor(dc, bg);
    SetDCBrushColor(dc, bg);
    LRESULT(GetStockObject(DC_BRUSH).0 as isize)
}

pub(super) unsafe fn begin(
    tree: HWND,
    layer: u64,
    original: String,
    rect: RECT,
    stamp: DocumentStamp,
) -> Result<()> {
    if active(tree) || rect.right <= rect.left {
        return Ok(());
    }
    let edit = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        w!("EDIT"),
        &HSTRING::from(original.as_str()),
        WS_CHILD | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
        Some(tree),
        Some(HMENU(ID as *mut _)),
        None,
        None,
    )?;
    let font = paint::ui_font(GetDpiForWindow(tree).max(96), 12, false);
    let raw = Rc::into_raw(Rc::new(Session {
        tree,
        layer,
        original,
        stamp,
        font,
        finishing: Cell::new(false),
        composing: Cell::new(false),
    }));
    if !SetWindowSubclass(edit, Some(edit_proc), SUBCLASS, raw as usize).as_bool() {
        drop(Rc::from_raw(raw));
        let _ = DestroyWindow(edit);
        return Err(Error::new(E_FAIL, "Cannot subclass layer name edit"));
    }
    SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
    SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(UNITS)), None);
    let _ = ShowWindow(edit, SW_SHOWNOACTIVATE);
    let _ = SetFocus(Some(edit));
    if GetFocus() != edit {
        dismiss(tree);
        return Err(Error::new(E_FAIL, "Cannot focus layer name edit"));
    }
    SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    Ok(())
}

unsafe fn name(edit: HWND) -> Option<String> {
    let mut buf = [0u16; UNITS + 1];
    let n = GetWindowTextLengthW(edit) as usize;
    if n > UNITS || GetWindowTextW(edit, &mut buf) as usize != n {
        return None;
    }
    let text = String::from_utf16(&buf[..n]).ok()?;
    let s = text.trim();
    (!s.is_empty() && s.chars().count() <= 128 && !s.chars().any(char::is_control))
        .then(|| s.to_owned())
}

unsafe fn finish(edit: HWND, session: &Session, commit: bool, refocus: bool) {
    if session.finishing.replace(true) {
        return;
    }
    let tree = session.tree;
    if commit {
        if let Some(label) = name(edit) {
            let mut ptr = 0;
            if label != session.original
                && GetWindowSubclass(tree, Some(tree_proc), TREE_SUBCLASS, Some(&mut ptr)).as_bool()
                && ptr != 0
            {
                let host = &*(ptr as *const TreeHost);
                if let Some(state) = menu::active_state(host) {
                    if session.stamp.matches(&state.canvas.borrow().editor)
                        && actions::can_rename(state, session.layer)
                    {
                        actions::enqueue_layer_edit(
                            host.owner.get(),
                            state,
                            session.layer,
                            otter_runtime::pin_layers::Edit::Rename(label),
                        );
                    }
                }
            }
        } else if refocus {
            session.finishing.set(false);
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            return;
        }
    }
    let _ = DestroyWindow(edit);
    if refocus && IsWindowVisible(tree).as_bool() {
        let _ = SetFocus(Some(tree));
    }
}

unsafe extern "system" fn edit_proc(
    edit: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    ptr: usize,
) -> LRESULT {
    catch_unwind(AssertUnwindSafe(|| {
        let raw = ptr as *const Session;
        // DestroyWindow can deliver WM_KILLFOCUS and WM_NCDESTROY synchronously.
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(edit, Some(edit_proc), id);
            let _release = Rc::from_raw(raw);
            return DefSubclassProc(edit, msg, wp, lp);
        }
        Rc::increment_strong_count(raw);
        let session = Rc::from_raw(raw);
        let enter = wp.0 == VK_RETURN.0 as usize;
        let escape = wp.0 == VK_ESCAPE.0 as usize;
        match msg {
            WM_IME_STARTCOMPOSITION => session.composing.set(true),
            WM_IME_ENDCOMPOSITION => session.composing.set(false),
            WM_KEYDOWN if (enter || escape) && !session.composing.get() => {
                finish(edit, &session, enter, true);
                return LRESULT(0);
            }
            WM_CHAR if enter || escape => return LRESULT(0),
            WM_CANCELMODE | WM_KILLFOCUS => {
                let result = DefSubclassProc(edit, msg, wp, lp);
                if is_rename_edit(edit) {
                    finish(
                        edit,
                        &session,
                        msg == WM_KILLFOCUS && !session.composing.get(),
                        false,
                    );
                }
                return result;
            }
            _ => {}
        }
        DefSubclassProc(edit, msg, wp, lp)
    }))
    .unwrap_or(LRESULT(0))
}
