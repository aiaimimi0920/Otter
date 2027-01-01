//! Dialog template declaration and modal entry for frozen-pixel confirmation surfaces.
use super::modal_shell;
use super::pin_egress_dialog_proc::procedure;
use super::pin_egress_dialog_state::{Header, Slot};
use crate::ui_text::text as tr;
use crate::win_prelude::windowsandmessaging::*;
use std::cell::RefCell;
use windows::core::Result;
use windows::Win32::Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, E_FAIL, HWND, LPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

pub(super) use super::pin_egress_dialog_controls::{
    checked, enable, failure, index, options, redraw, select, set_checked, value,
};
#[cfg(test)]
pub(super) use super::pin_egress_dialog_controls::{segment, send, set_segment};

pub(super) const PREVIEW: u16 = 100;
pub(super) const STATUS: u16 = 101;
pub(super) const ACCEPT: u16 = 102;
const BUTTON: u32 = WS_TABSTOP.0 | BS_OWNERDRAW as u32;

pub(super) trait Panel {
    unsafe fn init(&mut self, hwnd: HWND);
    unsafe fn pre_accept(&self, _hwnd: HWND) -> Result<bool> {
        Ok(true)
    }
    unsafe fn accept_failed(&mut self, _hwnd: HWND) {}
    unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16);
    unsafe fn tick(&mut self, hwnd: HWND);
    unsafe fn draw(&self, item: &DRAWITEMSTRUCT);
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Static,
    Combo,
    Edit,
    Button,
    Check,
    Segment(u16),
}

#[derive(Clone, Copy)]
pub(super) struct Item {
    pub id: u16,
    class: u16,
    style: u32,
    rect: [u16; 4],
    text: &'static str,
    pub kind: Kind,
}

impl Item {
    pub fn label(id: u16, rect: [u16; 4], text: &'static str) -> Self {
        Self {
            id,
            class: 0x82,
            style: 0,
            rect,
            text,
            kind: Kind::Static,
        }
    }
    pub fn combo(id: u16, rect: [u16; 4]) -> Self {
        Self {
            id,
            class: 0x85,
            style: WS_TABSTOP.0
                | WS_VSCROLL.0
                | (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32,
            rect,
            text: "",
            kind: Kind::Combo,
        }
    }
    pub fn check(id: u16, rect: [u16; 4], text: &'static str) -> Self {
        Self {
            id,
            class: 0x80,
            style: BUTTON,
            rect,
            text,
            kind: Kind::Check,
        }
    }
    pub fn segment(group: u16, id: u16, rect: [u16; 4], text: &'static str) -> Self {
        Self {
            id,
            class: 0x80,
            style: BUTTON,
            rect,
            text,
            kind: Kind::Segment(group),
        }
    }
    pub fn edit(id: u16, rect: [u16; 4]) -> Self {
        Self {
            id,
            class: 0x81,
            style: WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
            rect,
            text: "",
            kind: Kind::Edit,
        }
    }
    pub fn button(id: u16, rect: [u16; 4], text: &'static str) -> Self {
        Self {
            id,
            class: 0x80,
            style: BUTTON,
            rect,
            text,
            kind: Kind::Button,
        }
    }
}

#[cfg(test)]
#[path = "pin_egress_theme_tests.rs"]
pub(super) mod fixture;

fn shared_items(title: &'static str, accept: &'static str) -> [Item; 6] {
    [
        Item {
            id: modal_shell::TITLE_ID,
            class: 0x82,
            style: 0xd,
            rect: [0, 0, 430, 24],
            text: title,
            kind: Kind::Static,
        },
        Item::button(modal_shell::CLOSE_ID, [405, 4, 20, 16], ""),
        Item {
            id: PREVIEW,
            class: 0x82,
            style: 0xd,
            rect: [13, 32, 242, 156],
            text: "",
            kind: Kind::Static,
        },
        Item::label(STATUS, [10, 193, 410, 12], ""),
        Item::button(IDCANCEL.0 as u16, [242, 211, 74, 18], tr("common-cancel")),
        Item::button(ACCEPT, [322, 211, 100, 18], accept),
    ]
}

pub(super) unsafe fn show<P: Panel>(
    owner: HWND,
    panel: P,
    title: &'static str,
    accept: &'static str,
    specific: &[Item],
) -> Result<()> {
    let shared = shared_items(title, accept);
    let template = template(&shared, specific, title);
    let slot = Slot {
        header: Header::from_items(&shared, specific),
        panel: RefCell::new(panel),
    };
    SetLastError(ERROR_SUCCESS);
    let result = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure::<P>),
        LPARAM(&slot as *const _ as isize),
    );
    match result {
        code if code == IDCANCEL.0 as isize => Ok(()),
        _ if GetLastError() != ERROR_SUCCESS => Err(windows::core::Error::from_win32()),
        _ => Err(E_FAIL.into()),
    }
}

fn template(shared: &[Item], specific: &[Item], title: &str) -> Vec<u32> {
    fn word32(buf: &mut Vec<u16>, n: u32) {
        buf.extend([n as u16, (n >> 16) as u16]);
    }
    fn wide(buf: &mut Vec<u16>, text: &str) {
        buf.extend(text.encode_utf16().chain([0]));
    }
    let mut buf = Vec::new();
    word32(
        &mut buf,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | (DS_MODALFRAME | DS_SETFONT | DS_CENTER) as u32,
    );
    word32(&mut buf, 0);
    buf.extend([(shared.len() + specific.len()) as u16, 0, 0, 430, 234, 0, 0]);
    wide(&mut buf, title);
    buf.push(9);
    wide(&mut buf, "Microsoft YaHei UI");
    for item in shared.iter().chain(specific) {
        buf.resize(buf.len().next_multiple_of(2), 0);
        word32(&mut buf, WS_CHILD.0 | WS_VISIBLE.0 | item.style);
        word32(&mut buf, 0);
        buf.extend(item.rect);
        buf.extend([item.id, 0xffff, item.class]);
        wide(&mut buf, item.text);
        buf.push(0);
    }
    buf.resize(buf.len().next_multiple_of(2), 0);
    buf.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
