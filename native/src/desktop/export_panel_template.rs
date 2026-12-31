//! Export dialog creation order doubles as native Tab order; placement is in `layout`.
use super::{beautify, layout::*};
use crate::desktop::modal_shell;
use crate::ui_text::text as tr;
use crate::win_prelude::windowsandmessaging::*;

pub(super) fn template(long: bool, expanded: bool) -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let s = |v: &mut Vec<u16>, t: &str| v.extend(t.encode_utf16().chain([0]));

    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, 0);
    let footer_y = compute(LayoutFlags {
        long,
        ..Default::default()
    })
    .footer_y as u16;
    let modal_h = footer_y + 28;
    let items = items_spec(long, footer_y);
    v.extend([items.len() as u16, 0, 0, MODAL_W as u16, modal_h, 0, 0]);
    s(&mut v, tr("export-title"));
    v.push(9);
    s(&mut v, "Microsoft YaHei UI");

    for (id, cls, style, x, y, w, h, label) in items {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        let combo = if cls == 0x85 {
            CBS_OWNERDRAWFIXED as u32 | CBS_HASSTRINGS as u32
        } else {
            0
        };
        // Hidden rows still participate in native Tab order once expanded. Avoid
        // creating them visible only to hide and move them during WM_INITDIALOG.
        let id32 = i32::from(id);
        let body = matches!(
            id32,
            beautify::BACKGROUND_LABEL
                | beautify::RATIO_LABEL
                | beautify::PADDING_LABEL
                | beautify::RADIUS_LABEL
                | beautify::SHADOW_LABEL
        ) || (id32 != beautify::TOGGLE
            && beautify::Controls::button_ids().any(|n| n == id32));
        let visible = !matches!(
            id32,
            QUALITY_VALUE
                | QUALITY_LABEL_ID
                | WM_LSB_HINT
                | FILE_LABEL_ID
                | DIR_LABEL_ID
                | beautify::NOTE
                | beautify::RATIO_LABEL
        ) && (expanded || (!body && id32 != ORIGINAL_DRAFT));
        let show = if visible { WS_VISIBLE.0 } else { 0 };
        dw(&mut v, WS_CHILD.0 | show | style | combo);
        dw(&mut v, 0);
        v.extend([x, y, w, h, id, 0xFFFF, cls]);
        s(&mut v, label);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

fn items_spec(long: bool, footer_y: u16) -> Vec<(u16, u16, u32, u16, u16, u16, u16, &'static str)> {
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let edt = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    let preview_h = footer_y - 76;
    let mut out = preview_items::header();
    out.extend([
        // Card 1: Format pills + conditional quality readout
        (FMT_PNG as u16, 0x80, btn, 17, 49, 38, 15, "PNG"),
        (FMT_JPEG as u16, 0x80, btn, 57, 49, 40, 15, "JPEG"),
        (FMT_WEBP_LOSSY as u16, 0x80, btn, 99, 49, 40, 15, "WebP"),
        (
            FMT_WEBP_LOSSLESS as u16,
            0x80,
            btn,
            141,
            49,
            62,
            15,
            tr("export-webp-lossless"),
        ),
        (
            FORMAT_LABEL as u16,
            0x82,
            0,
            16,
            35,
            62,
            11,
            tr("export-format-label"),
        ),
        (FORMAT_TAG as u16, 0x82, 2, 80, 35, 124, 11, ""),
        (QUALITY_VALUE as u16, 0x82, 2, 148, 70, 56, 11, ""),
        (QUALITY_LABEL_ID as u16, 0x82, 0, 16, 70, 128, 11, ""),
        (beautify::NOTE as u16, 0x82, 0, 0, 0, 0, 0, ""),
        (
            beautify::BACKGROUND_LABEL as u16,
            0x82,
            0,
            16,
            109,
            72,
            11,
            tr("beautify-background-label"),
        ),
        (
            beautify::RATIO_LABEL as u16,
            0x82,
            0,
            16,
            142,
            188,
            10,
            tr("beautify-ratio-label"),
        ),
        // Card 2: Collapsible Beautify Frame controls
        (
            beautify::TOGGLE as u16,
            0x80,
            btn,
            16,
            80,
            116,
            ACTION_H as u16,
            tr("export-beautify-switch"),
        ),
        (
            super::remember::ID as u16,
            0x80,
            btn,
            136,
            80,
            68,
            ACTION_H as u16,
            tr("beautify-remember-default"),
        ),
    ]);
    for i in 0..6 {
        out.push((
            (beautify::PRESET_BASE + i) as u16,
            0x80,
            btn,
            0,
            0,
            0,
            0,
            "",
        ));
    }
    out.extend([
        ((beautify::BG_BASE) as u16, 0x80, btn, 16, 123, 19, 15, ""),
        (
            (beautify::BG_BASE + 1) as u16,
            0x80,
            btn,
            37,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 2) as u16,
            0x80,
            btn,
            58,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 3) as u16,
            0x80,
            btn,
            79,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 4) as u16,
            0x80,
            btn,
            100,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 5) as u16,
            0x80,
            btn,
            121,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 6) as u16,
            0x80,
            btn,
            142,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 7) as u16,
            0x80,
            btn,
            163,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 8) as u16,
            0x80,
            btn,
            184,
            123,
            19,
            15,
            "",
        ),
        (
            (beautify::BG_BASE + 9) as u16,
            0x80,
            btn,
            160,
            107,
            44,
            14,
            tr("beautify-custom"),
        ),
        (
            (beautify::RATIO_BASE) as u16,
            0x80,
            btn,
            17,
            154,
            38,
            14,
            "Auto",
        ),
        (
            (beautify::RATIO_BASE + 1) as u16,
            0x80,
            btn,
            57,
            154,
            35,
            14,
            "16:9",
        ),
        (
            (beautify::RATIO_BASE + 2) as u16,
            0x80,
            btn,
            94,
            154,
            35,
            14,
            "4:3",
        ),
        (
            (beautify::RATIO_BASE + 3) as u16,
            0x80,
            btn,
            131,
            154,
            35,
            14,
            "1:1",
        ),
        (
            (beautify::RATIO_BASE + 4) as u16,
            0x80,
            btn,
            168,
            154,
            35,
            14,
            "9:16",
        ),
        (
            beautify::FIRST_COLOR as u16,
            0x80,
            btn,
            120,
            107,
            16,
            14,
            "",
        ),
        (beautify::LAST_COLOR as u16, 0x80, btn, 139, 107, 16, 14, ""),
        (beautify::PADDING_LABEL as u16, 0x82, 0, 16, 173, 58, 11, ""),
        (beautify::RADIUS_LABEL as u16, 0x82, 0, 81, 173, 58, 11, ""),
        (beautify::SHADOW_LABEL as u16, 0x82, 0, 146, 173, 58, 11, ""),
        (
            beautify::HEADER_BASE as u16,
            0x80,
            btn,
            17,
            199,
            60,
            13,
            tr("beautify-header-none"),
        ),
        (
            (beautify::HEADER_BASE + 1) as u16,
            0x80,
            btn,
            80,
            199,
            60,
            13,
            tr("beautify-header-mac"),
        ),
        (
            (beautify::HEADER_BASE + 2) as u16,
            0x80,
            btn,
            143,
            199,
            60,
            13,
            tr("beautify-header-windows"),
        ),
        (
            beautify::AUTO_BALANCE as u16,
            0x80,
            btn,
            148,
            199,
            56,
            14,
            tr("beautify-auto-balance-short"),
        ),
        // Card 3: Dual Watermark row
        (
            WM_VIS_SWITCH as u16,
            0x80,
            btn,
            16,
            115,
            61,
            15,
            tr("export-visible-wm"),
        ),
        (
            WM_INV_SWITCH as u16,
            0x80,
            btn,
            80,
            115,
            75,
            15,
            tr("export-invisible-wm"),
        ),
        (
            WM_CONFIG_BTN as u16,
            0x80,
            btn,
            158,
            115,
            46,
            15,
            tr("export-config-wm"),
        ),
        (
            WM_LSB_HINT as u16,
            0x82,
            windows::Win32::System::SystemServices::SS_OWNERDRAW.0,
            16,
            133,
            188,
            23,
            tr("export-lsb-lossy-hint"),
        ),
        // Card 4: Destination Filename & Folder
        (FILE_LABEL_ID as u16, 0x82, 0, 0, 0, 0, 0, ""),
        (FILE_EDIT_ID as u16, 0x81, edt, 16, 140, 188, 16, ""),
        (DIR_LABEL_ID as u16, 0x82, 0, 0, 0, 0, 0, ""),
        (DIR_EDIT_ID as u16, 0x81, edt, 16, 159, 138, 16, ""),
        (
            BROWSE_ID as u16,
            0x80,
            btn,
            158,
            159,
            46,
            ACTION_H as u16,
            tr("export-browse-folder"),
        ),
    ]);
    if long {
        out.push((
            SPLIT_LABEL_ID as u16,
            0x82,
            0,
            16,
            180,
            136,
            12,
            tr("export-split-label"),
        ));
        out.push((
            SPLIT_COMBO_ID as u16,
            0x85,
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32,
            156,
            178,
            48,
            80,
            "",
        ));
    }
    out.extend(preview_items::items(footer_y, preview_h));
    out
}

#[path = "export_panel_preview_items.rs"]
mod preview_items;
pub(super) use preview_items::install_checkbox;
