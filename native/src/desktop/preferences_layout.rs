//! Native dialog geometry and visibility groups for the three preferences pages.
use super::*;
use crate::ui_text::text;

pub(super) const TABS: [i32; 3] = [301, 302, 303];
pub(super) const EDITS: [i32; 8] = [101, 102, 103, 104, 111, 112, 121, 122];
pub(super) const CHIPS: [&str; 4] = ["{date}", "{time}", "{title}", "{app}"];
pub(super) const PAGES: [&[i32]; 3] = [
    &[
        101, 102, 103, 104, 201, 202, 203, 204, 205, 206, 310, 311, 312, 313,
    ],
    &[111, 112, 211, 212, 213],
    &[121, 122, 221, 222, 223],
];
pub(super) const CARDS: [[[i32; 4]; 1]; 3] = [
    [[10, 155, 322, 20]],
    [[10, 32, 322, 62]],
    [[10, 32, 322, 62]],
];
pub(super) const FOOTER: [i32; 3] = [200, 139, 139];

pub(super) fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let edit = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    let right = ES_RIGHT as u32;
    let title = text("preferences-title");
    let items = [
        (
            modal_shell::TITLE_ID as i32,
            [0, 0, 126, 24],
            0x82,
            13,
            title,
        ),
        (
            modal_shell::CLOSE_ID as i32,
            [316, 4, 20, 16],
            0x80,
            btn,
            "",
        ),
        (301, [128, 5, 58, 14], 0x80, btn, text("preferences-naming")),
        (302, [190, 5, 58, 14], 0x80, btn, text("preferences-cache")),
        (
            303,
            [252, 5, 58, 14],
            0x80,
            btn,
            text("preferences-recycle"),
        ),
        (
            201,
            [10, 33, 320, 11],
            0x82,
            0,
            text("naming-save-template"),
        ),
        (101, [10, 46, 322, 17], 0x81, edit, ""),
        (
            202,
            [10, 68, 320, 11],
            0x82,
            0,
            text("naming-drag-template"),
        ),
        (102, [10, 81, 322, 17], 0x81, edit, ""),
        (
            203,
            [10, 103, 208, 11],
            0x82,
            0,
            text("naming-clipboard-template"),
        ),
        (103, [10, 116, 208, 17], 0x81, edit, ""),
        (
            204,
            [224, 103, 108, 11],
            0x82,
            0,
            text("naming-title-length"),
        ),
        (104, [224, 116, 108, 17], 0x81, edit | right, ""),
        (310, [10, 137, 42, 14], 0x80, btn, CHIPS[0]),
        (311, [56, 137, 42, 14], 0x80, btn, CHIPS[1]),
        (312, [102, 137, 42, 14], 0x80, btn, CHIPS[2]),
        (313, [148, 137, 42, 14], 0x80, btn, CHIPS[3]),
        (205, [17, 160, 74, 11], 0x82, 0, text("preferences-preview")),
        (206, [93, 159, 231, 13], 0x82, 13, ""),
        (
            211,
            [18, 42, 176, 12],
            0x82,
            0,
            text("preferences-cache-capacity"),
        ),
        (111, [200, 38, 124, 19], 0x81, edit | right, ""),
        (
            212,
            [18, 72, 176, 12],
            0x82,
            0,
            text("cache-dialog-retention"),
        ),
        (112, [200, 68, 124, 19], 0x81, edit | right, ""),
        (
            213,
            [10, 98, 322, 14],
            0x82,
            0,
            text("preferences-cache-help"),
        ),
        (
            221,
            [18, 42, 176, 12],
            0x82,
            0,
            text("recycle-dialog-entries"),
        ),
        (121, [200, 38, 124, 19], 0x81, edit | right, ""),
        (
            222,
            [18, 72, 176, 12],
            0x82,
            0,
            text("cache-dialog-retention"),
        ),
        (122, [200, 68, 124, 19], 0x81, edit | right, ""),
        (
            223,
            [10, 98, 322, 14],
            0x82,
            0,
            text("preferences-recycle-help"),
        ),
        (207, [10, 177, 322, 20], 0x82, 0, ""),
        (2, [168, 206, 62, 18], 0x80, btn, text("common-cancel")),
        (1, [236, 206, 96, 18], 0x80, btn, text("preferences-save")),
    ];
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, 0);
    v.extend([items.len() as u16, 0, 0, 342, 230, 0, 0]);
    string(&mut v, title);
    v.push(9);
    string(&mut v, "Microsoft YaHei UI");
    for (id, [x, y, w, h], class, style, value) in items {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        dw(
            &mut v,
            WS_CHILD.0
                | (if PAGES.iter().any(|ids| ids.contains(&id)) {
                    0
                } else {
                    WS_VISIBLE.0
                })
                | style,
        );
        dw(&mut v, 0);
        v.extend([x, y, w, h, id as u16, 0xffff, class]);
        string(&mut v, value);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|pair| u32::from(pair[0]) | (u32::from(pair[1]) << 16))
        .collect()
}
