//! Borderless dark-glass layout for Port Visibility with inline one-click row pills + keyboard-accessible controls.
use super::*;
use crate::desktop::modal_shell;

pub(super) const CARDS: [[i32; 4]; 0] = [];
pub(super) const FOOTER_Y: i32 = 166;

pub(super) fn template() -> Vec<u32> {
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
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32,
    );
    dword(&mut data, 0);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let items = [
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            320,
            24,
            crate::ui_text::text("port-visibility-title"),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 294, 4, 20, 16, ""),
        (
            PORTS,
            0x83,
            WS_TABSTOP.0
                | WS_VSCROLL.0
                | LBS_NOTIFY as u32
                | LBS_NOINTEGRALHEIGHT as u32
                | LBS_OWNERDRAWFIXED as u32
                | LBS_HASSTRINGS as u32,
            10,
            29,
            300,
            121,
            "",
        ),
        (DEFAULT, 0x82, 0, 0, 0, 0, 0, ""),
        (
            MODE,
            0x85,
            CBS_DROPDOWNLIST as u32 | CBS_OWNERDRAWFIXED as u32 | CBS_HASSTRINGS as u32,
            0,
            0,
            0,
            0,
            "",
        ),
        (STATUS, 0x82, 0, 16, 151, 288, 13, ""),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            166,
            172,
            68,
            18,
            crate::ui_text::text("common-cancel"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            btn,
            240,
            172,
            70,
            18,
            crate::ui_text::text("common-ok"),
        ),
    ];
    data.extend([items.len() as u16, 0, 0, 320, 196, 0, 0]);
    string(&mut data, crate::ui_text::text("port-visibility-title"));
    data.push(9);
    string(&mut data, "Microsoft YaHei UI");
    for (id, class, style, x, y, width, height, text) in items {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        dword(
            &mut data,
            WS_CHILD.0
                | if matches!(id, MODE | DEFAULT) {
                    style
                } else {
                    WS_VISIBLE.0 | style
                },
        );
        dword(&mut data, 0);
        data.extend([x, y, width, height, id, 0xffff, class]);
        string(&mut data, text);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|v| v[0] as u32 | ((v[1] as u32) << 16))
        .collect()
}
