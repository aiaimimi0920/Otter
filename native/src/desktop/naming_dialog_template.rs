//! Borderless dark-glass template for File Naming Settings with clickable placeholder chips.
use crate::desktop::modal_shell;
use crate::ui_text::text as tr;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) const CHIP_BASE: i32 = 310;
pub(super) const CHIPS: [&str; 6] = [
    "{date}",
    "{time}",
    "{width}x{height}",
    "{shortId}",
    "{sourceApp}",
    "{windowTitle}",
];
pub(super) const CARDS: [[i32; 4]; 2] = [[10, 28, 360, 114], [10, 146, 360, 44]];
pub(super) const FOOTER_Y: i32 = 196;

pub(super) fn template() -> Vec<u32> {
    let mut data = Vec::<u16>::new();
    let string = |d: &mut Vec<u16>, s: &str| d.extend(s.encode_utf16().chain([0]));
    let dword = |d: &mut Vec<u16>, v: u32| d.extend([v as u16, (v >> 16) as u16]);
    dword(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    dword(&mut data, 0);
    let edit = WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let items = [
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            380,
            24,
            tr("naming-title"),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 354, 4, 20, 16, ""),
        (201, 0x82, 0, 18, 36, 92, 13, tr("naming-save-template")),
        (101, 0x81, edit, 114, 34, 248, 16, ""),
        (202, 0x82, 0, 18, 56, 92, 13, tr("naming-drag-template")),
        (102, 0x81, edit, 114, 54, 248, 16, ""),
        (
            203,
            0x82,
            0,
            18,
            76,
            92,
            13,
            tr("naming-clipboard-template"),
        ),
        (103, 0x81, edit, 114, 74, 248, 16, ""),
        (204, 0x82, 0, 18, 96, 92, 13, tr("naming-title-length")),
        (104, 0x81, edit | ES_NUMBER as u32, 114, 94, 72, 16, ""),
        (CHIP_BASE as u16, 0x80, btn, 18, 118, 48, 14, "+ {date}"),
        (
            (CHIP_BASE + 1) as u16,
            0x80,
            btn,
            70,
            118,
            48,
            14,
            "+ {time}",
        ),
        ((CHIP_BASE + 2) as u16, 0x80, btn, 122, 118, 52, 14, "+ WxH"),
        (
            (CHIP_BASE + 3) as u16,
            0x80,
            btn,
            178,
            118,
            58,
            14,
            "+ {shortId}",
        ),
        (
            (CHIP_BASE + 4) as u16,
            0x80,
            btn,
            240,
            118,
            58,
            14,
            "+ {sourceApp}",
        ),
        (
            (CHIP_BASE + 5) as u16,
            0x80,
            btn,
            302,
            118,
            60,
            14,
            "+ {windowTitle}",
        ),
        (105, 0x82, 0, 18, 152, 344, 32, tr("naming-placeholders")),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            224,
            202,
            68,
            18,
            tr("common-cancel"),
        ),
        (IDOK.0 as u16, 0x80, btn, 298, 202, 72, 18, tr("common-ok")),
    ];
    data.extend([items.len() as u16, 0, 0, 380, 226, 0, 0]);
    string(&mut data, tr("naming-title"));
    data.push(9);
    string(&mut data, "Microsoft YaHei UI");
    for (id, class, style, x, y, width, height, text) in items {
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
        .map(|pair| u32::from(pair[0]) | (u32::from(pair[1]) << 16))
        .collect()
}
