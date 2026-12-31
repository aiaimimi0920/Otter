//! The EDIT owns text, caret, undo, clipboard shortcuts and IME composition. A
//! captured menu forwards pointer selection without letting EDIT steal capture.
use super::*;
use crate::native_menu::cascade::{side_edit, SidePanel};
use std::cell::Cell;
use windows::core::HSTRING;
use windows::Win32::UI::Controls::{EM_CHARFROMPOS, EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};

pub(super) const ID: usize = 404;

#[derive(Default)]
pub(super) struct Search {
    pub edit: HWND,
    font: HFONT,
    anchor: Cell<Option<usize>>,
}
impl Search {
    pub unsafe fn mount(
        &mut self,
        parent: HWND,
        lib: usize,
        dpi: u32,
        changed: bool,
    ) -> Result<()> {
        if changed {
            self.anchor.set(None);
        }
        if lib == GROUPS_LIB {
            if !self.edit.is_invalid() {
                let _ = ShowWindow(self.edit, SW_HIDE);
            }
            return Ok(());
        }
        if self.edit.is_invalid() {
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                1,
                1,
                Some(parent),
                Some(HMENU(ID as *mut _)),
                None,
                None,
            )?;
            if let Err(error) = side_edit::attach(edit) {
                let _ = DestroyWindow(edit);
                return Err(error);
            }
            self.edit = edit;
            SendMessageW(self.edit, EM_SETLIMITTEXT, Some(WPARAM(256)), None);
        }
        if changed {
            self.clear()?;
            let hint = HSTRING::from(crate::ui_text::text(Page::flyout(lib).search()));
            SendMessageW(
                self.edit,
                EM_SETCUEBANNER,
                Some(WPARAM(1)),
                Some(LPARAM(hint.as_ptr() as isize)),
            );
        }
        let px = |v| (v * dpi as i32 + 48) / 96;
        let font = paint::make_font(px(13), 400);
        if !font.is_invalid() {
            SendMessageW(
                self.edit,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            self.release_font();
            self.font = font;
        }
        SetWindowPos(
            self.edit,
            None,
            px(32),
            px(13),
            px(230),
            px(18),
            SWP_SHOWWINDOW | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    unsafe fn release_font(&self) {
        if !self.font.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
        }
    }
    pub fn dragging(&self) -> bool {
        self.anchor.get().is_some()
    }
    pub unsafe fn clear(&self) -> Result<()> {
        SetWindowTextW(self.edit, w!(""))
    }

    pub unsafe fn sync(&self, win: &Window, side: &mut SidePanel) -> bool {
        side.focus_edit(self.edit);
        for &(msg, _, screen) in &side.events {
            if msg == WM_LBUTTONDOWN {
                let local = POINT {
                    x: screen.x - win.bounds.left,
                    y: screen.y - win.bounds.top,
                };
                if win.model.borrow().hit(local) != Some(Hit::Search) {
                    continue;
                }
                let _ = SetFocus(Some(self.edit));
            } else if !self.dragging() || !matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP) {
                continue;
            }
            let mut p = screen;
            if ScreenToClient(self.edit, &mut p).as_bool() {
                let packed = (p.x.clamp(0, 32767) | (1 << 16)) as isize;
                let pos = SendMessageW(self.edit, EM_CHARFROMPOS, None, Some(LPARAM(packed))).0
                    as usize
                    & 0xffff;
                if msg == WM_LBUTTONDOWN {
                    self.anchor.set(Some(pos));
                }
                SendMessageW(
                    self.edit,
                    EM_SETSEL,
                    Some(WPARAM(self.anchor.get().unwrap_or(pos))),
                    Some(LPARAM(pos as isize)),
                );
            }
            if msg == WM_LBUTTONUP {
                self.anchor.set(None);
            }
        }
        let focused = GetFocus() == self.edit;
        let read = {
            let m = win.model.borrow();
            m.edit_dirty && !m.busy
        };
        let query = (read && !side_edit::composing(self.edit)).then(|| {
            let mut buf = [0u16; 257];
            let len = GetWindowTextW(self.edit, &mut buf) as usize;
            String::from_utf16_lossy(&buf[..len])
        });
        let mut m = win.model.borrow_mut();
        let changed = m.focus != focused;
        m.focus = focused;
        query.is_some_and(|q| m.set_query(q)) || changed
    }
}
impl Drop for Search {
    fn drop(&mut self) {
        unsafe {
            self.release_font();
        }
    }
}
