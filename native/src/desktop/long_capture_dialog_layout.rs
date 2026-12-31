//! Borderless Graphite right-angle layout and owner-draw chrome for manual scrolling capture.
use crate::desktop::{
    image::Image,
    modal_shell::{self, aa, controls::Style},
};
use crate::ui_text::text as tr;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemServices::SS_OWNERDRAW;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, DS_MODALFRAME, DS_SETFONT, WM_DRAWITEM, WS_CHILD, WS_CLIPCHILDREN, WS_EX_TOPMOST,
    WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

const CARDS_DLU: [[i32; 4]; 2] = [[6, 28, 368, 146], [6, 178, 368, 182]];
const MODAL_BUTTONS: [i32; 12] = [1, 2, 101, 102, 105, 106, 107, 108, 109, 110, 111, 112];

pub(super) fn template() -> Vec<u32> {
    fn string(data: &mut Vec<u16>, value: &str) {
        data.extend(value.encode_utf16());
        data.push(0);
    }
    fn dword(data: &mut Vec<u16>, value: u32) {
        data.extend([value as u16, (value >> 16) as u16]);
    }
    let mut data = Vec::new();
    dword(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    dword(&mut data, WS_EX_TOPMOST.0);
    data.extend([16, 0, 0, 380, 366, 0, 0]);
    string(&mut data, tr("long-capture-title"));
    data.push(9);
    string(&mut data, "Segoe UI");
    let od_btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    for (id, class, style, x, y, width, height, text) in [
        (
            modal_shell::TITLE_ID,
            0x82,
            SS_OWNERDRAW.0,
            0,
            0,
            380,
            24,
            tr("long-capture-title"),
        ),
        (
            modal_shell::CLOSE_ID,
            0x80,
            BS_OWNERDRAW as u32,
            356,
            3,
            20,
            18,
            "",
        ),
        (
            103,
            0x82,
            0x80, // SS_NOPREFIX
            12,
            33,
            356,
            28,
            tr("long-capture-first-frame"),
        ),
        (104, 0x82, SS_OWNERDRAW.0, 10, 182, 360, 174, ""),
        (
            102,
            0x80,
            od_btn,
            12,
            65,
            56,
            20,
            tr("long-capture-preview"),
        ),
        (
            101,
            0x80,
            od_btn,
            72,
            65,
            84,
            20,
            tr("long-capture-current-frame"),
        ),
        (
            1,
            0x80,
            od_btn,
            160,
            65,
            124,
            20,
            tr("long-capture-finish-pin"),
        ),
        (2, 0x80, od_btn, 288, 65, 80, 20, tr("common-cancel")),
        (107, 0x80, od_btn, 12, 91, 108, 20, tr("long-capture-down")),
        (
            105,
            0x80,
            od_btn,
            125,
            91,
            120,
            20,
            tr("long-capture-scroll"),
        ),
        (106, 0x80, od_btn, 250, 91, 118, 20, tr("long-capture-auto")),
        (
            108,
            0x80,
            od_btn,
            12,
            117,
            85,
            20,
            tr("long-capture-frame-up"),
        ),
        (
            109,
            0x80,
            od_btn,
            102,
            117,
            85,
            20,
            tr("long-capture-frame-left"),
        ),
        (
            110,
            0x80,
            od_btn,
            192,
            117,
            85,
            20,
            tr("long-capture-frame-right"),
        ),
        (
            111,
            0x80,
            od_btn,
            282,
            117,
            86,
            20,
            tr("long-capture-frame-down"),
        ),
        (
            112,
            0x80,
            od_btn,
            12,
            143,
            356,
            20,
            tr("long-capture-record-stop"),
        ),
    ] {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        dword(&mut data, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut data, 0);
        data.extend([x, y, width, height, id, 0xffff, class]);
        string(&mut data, text);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

pub(super) unsafe fn install_modal(hwnd: HWND) {
    let _ = modal_shell::install(hwnd, &[], &[], &MODAL_BUTTONS);
}

pub(super) unsafe fn handle_modal_theme(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    preview: Option<&Image>,
    auto_running: bool,
) -> Option<isize> {
    if msg == WM_DRAWITEM && wp.0 == 104 && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let colors = modal_shell::theme(hwnd)
            .unwrap_or(neuro_mini_ui::theme::Graphite::Dark)
            .colors();
        aa::rounded(item.hDC, item.rcItem, 0, colors.field, colors.edge);
        super::preview::paint_pixels(item, preview);
        return Some(1);
    }
    if let Some(handled) = modal_shell::handle_chrome(hwnd, msg, wp, lp, &CARDS_DLU, None) {
        return Some(handled);
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let id = item.CtlID as i32;
        if MODAL_BUTTONS.contains(&id) {
            let style = match id {
                1 => Style::Primary,
                112 => Style::Danger,
                106 if auto_running => Style::Danger,
                107 => Style::Pill { active: true },
                _ => Style::Ghost,
            };
            modal_shell::controls::draw(item, style, modal_shell::BG_CARD);
            return Some(1);
        }
    }
    None
}
