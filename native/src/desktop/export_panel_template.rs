//! Native export control layout; keep slider behavior independent of page choices.
use super::layout::{BROWSE_ID, DIR_EDIT_ID, FILE_EDIT_ID, PREVIEW_ID};
use crate::ui_text::text as tr;
use windows::Win32::UI::WindowsAndMessaging::*;
pub(super) fn template(long: bool) -> Vec<u32> {
    fn text(v: &mut Vec<u16>, s: &str) {
        v.extend(s.encode_utf16());
        v.push(0);
    }
    fn dword(v: &mut Vec<u16>, n: u32) {
        v.extend([n as u16, (n >> 16) as u16]);
    }
    let mut v = Vec::new();
    dword(
        &mut v,
        WS_POPUP.0
            | WS_CLIPCHILDREN.0
            | WS_BORDER.0
            | WS_SYSMENU.0
            | DS_MODALFRAME as u32
            | DS_SETFONT as u32,
    );
    dword(&mut v, 0);
    let extra = if long { 24 } else { 0 };
    v.extend([if long { 32 } else { 30 }, 0, 0, 568, 280 + extra, 0, 0]);
    text(&mut v, tr("export-title"));
    v.push(9);
    text(&mut v, "Microsoft YaHei UI");

    let owner_btn = WS_TABSTOP.0 | 0x000B; // BS_OWNERDRAW
    let edit_style = WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    for (id, class, style, x, y, w, h, s) in [
        (350, 0x82, 0x000d, 0, 0, 568, 20, tr("export-title")),
        (202, 0x82, 0, 12, 9, 300, 13, tr("export-format-label")),
        (101, 0x80, owner_btn, 12, 24, 56, 18, "PNG"),
        (102, 0x80, owner_btn, 72, 24, 56, 18, "JPEG"),
        (
            103,
            0x80,
            owner_btn,
            132,
            24,
            88,
            18,
            tr("export-webp-lossless"),
        ),
        (
            104,
            0x80,
            owner_btn,
            224,
            24,
            88,
            18,
            tr("export-webp-lossy"),
        ),
        (200, 0x82, 0, 12, 47, 300, 13, ""),
        (201, 0x82, 0, 12, 81, 300, 13, ""),
        (203, 0x82, 0, 12, 99, 300, 13, tr("export-folder-label")),
        (DIR_EDIT_ID as u16, 0x81, edit_style, 12, 114, 242, 18, ""),
        (
            BROWSE_ID as u16,
            0x80,
            owner_btn,
            258,
            114,
            54,
            18,
            tr("export-browse-folder"),
        ),
        (204, 0x82, 0, 12, 137, 300, 13, tr("export-filename-label")),
        (FILE_EDIT_ID as u16, 0x81, edit_style, 12, 152, 300, 18, ""),
        (301, 0x82, 0, 12, 176, 44, 16, tr("export-effect-label")),
        (
            302,
            0x85,
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            58,
            174,
            88,
            130,
            "",
        ),
        (
            303,
            0x85,
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32,
            146,
            174,
            42,
            100,
            "",
        ),
        (
            304,
            0x81,
            edit_style | ES_NUMBER as u32,
            230,
            174,
            25,
            16,
            "",
        ),
        (311, 0x82, 0, 189, 176, 40, 16, tr("export-padding-label")),
        (312, 0x82, 0, 257, 176, 30, 16, tr("export-radius-label")),
        (
            305,
            0x81,
            edit_style | ES_NUMBER as u32,
            288,
            174,
            24,
            16,
            "",
        ),
        (306, 0x82, 0, 12, 196, 74, 13, ""),
        (
            307,
            0x85,
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            90,
            200,
            82,
            90,
            "",
        ),
        (
            332,
            0x80,
            owner_btn,
            324,
            234 + extra,
            112,
            18,
            tr("export-before"),
        ),
        (
            333,
            0x80,
            owner_btn,
            441,
            234 + extra,
            115,
            18,
            tr("export-after"),
        ),
        (308, 0x80, owner_btn, 176, 200, 66, 18, ""),
        (309, 0x80, owner_btn, 246, 200, 66, 18, ""),
        (
            PREVIEW_ID as u16,
            0x82,
            0x000D,
            324,
            9,
            232,
            224 + extra,
            "",
        ),
        (
            330,
            0x80,
            owner_btn,
            12,
            234 + extra,
            126,
            18,
            tr("watermark-title"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            owner_btn,
            176,
            234 + extra,
            66,
            18,
            tr("export-confirm-button"),
        ),
        (
            IDCANCEL.0 as u16,
            0x80,
            owner_btn,
            246,
            234 + extra,
            66,
            18,
            tr("common-cancel"),
        ),
    ]
    .into_iter()
    .chain(
        [
            (320, 0x82, 0, 12, 226, 187, 16, tr("export-split-label")),
            (
                321,
                0x85,
                WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32,
                202,
                224,
                110,
                80,
                "",
            ),
        ]
        .into_iter()
        .take(if long { 2 } else { 0 }),
    ) {
        if !v.len().is_multiple_of(2) {
            v.push(0);
        }
        let combo = if class == 0x85 {
            CBS_OWNERDRAWFIXED as u32 | CBS_HASSTRINGS as u32
        } else {
            0
        };
        dword(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style | combo);
        dword(&mut v, 0);
        v.extend([
            x,
            if id == 350 { y } else { y + 20 },
            w,
            h,
            id,
            0xffff,
            class,
        ]);
        text(&mut v, s);
        v.push(0);
    }
    if !v.len().is_multiple_of(2) {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
