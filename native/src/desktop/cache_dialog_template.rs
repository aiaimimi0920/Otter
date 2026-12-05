//! Borderless dark-glass cache-dialog layout with one-click byte quota chips.
use crate::desktop::modal_shell;
use crate::ui_text::text as tr;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) const CHIP_BASE: i32 = 310;
pub(super) const PRESETS: [(&str, &str); 4] = [
    ("256 MiB", "268435456"),
    ("1 GiB", "1073741824"),
    ("4 GiB", "4294967296"),
    ("0", "0"),
];
pub(super) const CARDS: [[i32; 4]; 2] = [[10, 28, 310, 68], [10, 100, 310, 36]];
pub(super) const FOOTER_Y: i32 = 142;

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
            330,
            24,
            tr("cache-dialog-title"),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 304, 4, 20, 16, ""),
        (201, 0x82, 0, 18, 36, 98, 13, tr("cache-dialog-capacity")),
        (101, 0x81, edit, 120, 34, 192, 16, ""),
        (CHIP_BASE as u16, 0x80, btn, 120, 53, 46, 13, PRESETS[0].0),
        (
            (CHIP_BASE + 1) as u16,
            0x80,
            btn,
            170,
            53,
            44,
            13,
            PRESETS[1].0,
        ),
        (
            (CHIP_BASE + 2) as u16,
            0x80,
            btn,
            218,
            53,
            44,
            13,
            PRESETS[2].0,
        ),
        (
            (CHIP_BASE + 3) as u16,
            0x80,
            btn,
            266,
            53,
            46,
            13,
            PRESETS[3].0,
        ),
        (202, 0x82, 0, 18, 74, 98, 13, tr("cache-dialog-retention")),
        (102, 0x81, edit, 120, 72, 92, 16, ""),
        (103, 0x82, 0, 18, 106, 294, 26, tr("cache-dialog-help")),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            176,
            148,
            68,
            18,
            tr("common-cancel"),
        ),
        (IDOK.0 as u16, 0x80, btn, 250, 148, 70, 18, tr("common-ok")),
    ];
    data.extend([items.len() as u16, 0, 0, 330, 172, 0, 0]);
    string(&mut data, tr("cache-dialog-title"));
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
