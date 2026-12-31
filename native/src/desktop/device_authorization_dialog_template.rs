//! Loom connection / Art ID layout. Reserve validation space directly below the primary edit.
use crate::desktop::modal_shell;
use crate::ui_text::text as tr;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, DS_MODALFRAME, DS_SETFONT, ES_AUTOHSCROLL, ES_PASSWORD, IDCANCEL, IDOK,
    WS_BORDER, WS_CHILD, WS_CLIPCHILDREN, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

pub(super) fn cards(art: bool) -> &'static [[i32; 4]] {
    const LOOM: [[i32; 4]; 1] = [[10, 28, 320, 88]];
    const ART: [[i32; 4]; 1] = [[10, 28, 320, 62]];
    if art {
        &ART
    } else {
        &LOOM
    }
}

pub(super) fn footer_y(art: bool) -> i32 {
    if art {
        98
    } else {
        124
    }
}

pub(super) fn template(art: bool) -> Vec<u32> {
    fn string(data: &mut Vec<u16>, text: &str) {
        data.extend(text.encode_utf16());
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
    dword(&mut data, 0);
    let fy = footer_y(art) as u16;
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let items = [
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            340,
            24,
            if art {
                tr("device-dialog-open-art")
            } else {
                tr("device-dialog-connect-loom")
            },
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 314, 4, 20, 16, ""),
        (
            201,
            0x82,
            0,
            18,
            34,
            304,
            12,
            if art {
                "Art ID"
            } else {
                tr("device-dialog-endpoint")
            },
        ),
        (
            101,
            0x81,
            WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32,
            18,
            48,
            304,
            17,
            "",
        ),
        (202, 0x82, 0, 18, 91, 108, 13, tr("device-dialog-code")),
        (
            102,
            0x81,
            WS_BORDER.0 | WS_TABSTOP.0 | ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32,
            128,
            89,
            194,
            17,
            "",
        ),
        (103, 0x82, 0, 18, 68, 304, 20, ""),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            186,
            fy + 5,
            68,
            18,
            tr("common-cancel"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            btn,
            260,
            fy + 5,
            70,
            18,
            if art {
                tr("common-ok")
            } else {
                tr("device-dialog-connect")
            },
        ),
    ];
    data.extend([items.len() as u16, 0, 0, 340, fy + 28, 0, 0]);
    string(
        &mut data,
        if art {
            tr("device-dialog-art-preview")
        } else {
            tr("device-dialog-connect-loom")
        },
    );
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
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
