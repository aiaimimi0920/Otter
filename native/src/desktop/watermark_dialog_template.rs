//! Borderless dark-glass template and subtab visibility mapping for Watermark Settings
//! (Subtab 0 = Visible, Subtab 1 = Invisible Algorithm, Subtab 2 = Blind Detector).
use crate::desktop::modal_shell;
use crate::ui_text::text as tr;
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

pub(super) const TAB_VIS: i32 = 501;
pub(super) const TAB_INV: i32 = 502;
pub(super) const TAB_DET: i32 = 503;

pub(super) const VIS_SWITCH: i32 = 10;
pub(super) const VIS_PATTERN: i32 = 11;
pub(super) const VIS_ANGLE: i32 = 13;
pub(super) const VIS_STEP_X: i32 = 14;
pub(super) const VIS_STEP_Y: i32 = 15;
pub(super) const VIS_SIZE_SLIDER: i32 = 16;
pub(super) const VIS_COLOR_BTN: i32 = 17;
pub(super) const VIS_OPACITY_SLIDER: i32 = 18;
pub(super) const ERR_LABEL: i32 = 19;
pub(super) const PREVIEW_BOX: i32 = 21;
pub(super) const PREVIEW_HDR: i32 = 22;
pub(super) const LOCAL_NOTE: i32 = 23;
pub(super) const POS_BASE: i32 = 60;
pub(super) const CHIP_BASE: i32 = 70;
pub(super) const VIS_PRESET_BASE: i32 = 74;
pub(super) const VIS_PRESETS: [u32; 4] = [0xFFFFFF, 0xD9FF38, 0x38BDF8, 0xF87171];

pub(super) const INV_SWITCH: i32 = 510;
pub(super) const INV_ALG_DCT: i32 = 511;
pub(super) const INV_ALG_DWT: i32 = 512;
pub(super) const INV_ALG_LSB: i32 = 513;
pub(super) const INV_PAYLOAD: i32 = 514;
pub(super) const INV_STR_BASE: i32 = 515;
pub(super) const INV_KEY: i32 = 518;
pub(super) const INV_LENS_EYE: i32 = 520;
pub(super) const INV_LENS_XRAY: i32 = 521;
pub(super) const INV_CHIP_DATE: i32 = 522;
pub(super) const INV_CHIP_TIME: i32 = 523;
pub(super) const INV_LENS_STATUS: i32 = 524;
pub(super) const INV_PSNR: i32 = 525;

pub(super) const DET_FILE: i32 = 530;
pub(super) const DET_CLIP: i32 = 531;
pub(super) const DET_STATUS: i32 = 532;
pub(super) const DET_OUT: i32 = 533;
pub(super) const DET_COPY: i32 = 534;
pub(super) const DET_KEY: i32 = 535;
pub(super) const DET_META: i32 = 536;
pub(super) const VIS_SIZE_VAL: i32 = 51;
pub(super) const VIS_OPACITY_VAL: i32 = 52;
const DETECTOR_CONTROLS: &[i32] = &[
    DET_FILE, DET_CLIP, 544, 545, 546, 547, DET_KEY, DET_STATUS, DET_META, DET_OUT, DET_COPY,
];

pub(super) const MODAL_W: u16 = 384;
pub(super) const FOOTER_Y: i32 = 248;

pub(super) const POS_KEYS: [&str; 6] = [
    "watermark-tile",
    "watermark-tl",
    "watermark-tr",
    "watermark-bl",
    "watermark-br",
    "watermark-bc",
];

pub(super) const TOKENS: [&str; 4] = ["{date}", "{time}", "{sourceApp}", "{width}x{height}"];

pub(super) fn cards_for_tab(tab: u8, tile_mode: bool) -> &'static [[i32; 4]] {
    const VIS_CORNER_CARDS: [[i32; 4]; 5] = [
        [8, 30, 204, 30],
        [8, 64, 204, 50],
        [8, 118, 204, 46],
        [8, 168, 204, 43],
        [218, 30, 158, 212],
    ];
    const VIS_TILE_CARDS: [[i32; 4]; 5] = [
        [8, 30, 204, 30],
        [8, 64, 204, 50],
        [8, 118, 204, 46],
        [8, 168, 204, 74],
        [218, 30, 158, 212],
    ];
    const INV_CARDS: [[i32; 4]; 4] = [
        [8, 30, 204, 30],
        [8, 64, 204, 112],
        [8, 180, 204, 62],
        [218, 30, 158, 212],
    ];
    const DET_CARDS: [[i32; 4]; 4] = [
        [8, 30, 368, 42],
        [8, 77, 181, 48],
        [195, 77, 181, 48],
        [8, 130, 368, 112],
    ];
    match tab {
        1 => &INV_CARDS,
        2 => &DET_CARDS,
        _ if tile_mode => &VIS_TILE_CARDS,
        _ => &VIS_CORNER_CARDS,
    }
}

pub(super) fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let s = |v: &mut Vec<u16>, t: &str| v.extend(t.encode_utf16().chain([0]));
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, 0);
    let items = items_spec();
    v.extend([items.len() as u16, 0, 0, MODAL_W, 276, 0, 0]);
    s(&mut v, tr("watermark-title"));
    v.push(9);
    s(&mut v, "Microsoft YaHei UI");
    for (id, cls, style, [x, y, w, h], label) in items {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        dw(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style);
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

type Spec = (u16, u16, u32, [u16; 4], &'static str);

fn items_spec() -> Vec<Spec> {
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let edt = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    let b = |id: i32, r: [u16; 4], t: &'static str| -> Spec { (id as u16, 0x80, btn, r, t) };
    let l = |id: i32, r: [u16; 4], t: &'static str| -> Spec { (id as u16, 0x82, 0, r, t) };
    let lr = |id: i32, r: [u16; 4], t: &'static str| -> Spec { (id as u16, 0x82, 2, r, t) };
    let e = |id: i32, ex: u32, r: [u16; 4]| -> Spec { (id as u16, 0x81, edt | ex, r, "") };
    vec![
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            [2, 2, 118, 20],
            tr("watermark-title"),
        ),
        b(TAB_VIS, [126, 5, 58, 14], tr("watermark-tab-visible")),
        b(TAB_INV, [186, 5, 102, 14], tr("watermark-tab-invisible")),
        b(TAB_DET, [290, 5, 63, 14], tr("watermark-tab-detect")),
        b(modal_shell::CLOSE_ID as i32, [360, 4, 16, 16], ""),
        // Subtab 0: Visible watermark
        b(
            VIS_SWITCH,
            [16, 33, 188, 24],
            tr("watermark-visible-switch"),
        ),
        l(49, [0, 0, 0, 0], ""),
        l(40, [16, 68, 84, 11], tr("watermark-pattern")),
        lr(48, [102, 68, 102, 11], tr("watermark-chip-hint")),
        e(VIS_PATTERN, 0, [16, 80, 188, 16]),
        b(CHIP_BASE, [16, 99, 34, 12], "{date}"),
        b(CHIP_BASE + 1, [53, 99, 34, 12], "{time}"),
        b(CHIP_BASE + 2, [90, 99, 48, 12], "{sourceApp}"),
        b(CHIP_BASE + 3, [141, 99, 63, 12], "{width}×{height}"),
        l(41, [16, 122, 188, 11], tr("watermark-position")),
        b(POS_BASE, [16, 134, 60, 13], tr(POS_KEYS[0])),
        b(POS_BASE + 1, [80, 134, 60, 13], tr(POS_KEYS[1])),
        b(POS_BASE + 2, [144, 134, 60, 13], tr(POS_KEYS[2])),
        b(POS_BASE + 3, [16, 149, 60, 13], tr(POS_KEYS[3])),
        b(POS_BASE + 5, [80, 149, 60, 13], tr(POS_KEYS[5])),
        b(POS_BASE + 4, [144, 149, 60, 13], tr(POS_KEYS[4])),
        l(46, [16, 174, 88, 11], tr("watermark-style-label")),
        b(
            VIS_PRESET_BASE,
            [112, 172, 16, 14],
            tr("watermark-color-white"),
        ),
        b(
            VIS_PRESET_BASE + 1,
            [131, 172, 16, 14],
            tr("watermark-color-lime"),
        ),
        b(
            VIS_PRESET_BASE + 2,
            [150, 172, 16, 14],
            tr("watermark-color-sky"),
        ),
        b(
            VIS_PRESET_BASE + 3,
            [169, 172, 16, 14],
            tr("watermark-color-coral"),
        ),
        b(
            VIS_COLOR_BTN,
            [188, 172, 16, 14],
            tr("watermark-color-pick"),
        ),
        l(45, [16, 188, 52, 10], tr("watermark-size")),
        lr(VIS_SIZE_VAL, [70, 188, 36, 10], ""),
        l(47, [114, 188, 54, 10], tr("watermark-opacity")),
        lr(VIS_OPACITY_VAL, [170, 188, 34, 10], ""),
        l(42, [16, 214, 60, 10], tr("watermark-angle")),
        e(VIS_ANGLE, ES_RIGHT as u32, [16, 224, 60, 15]),
        l(43, [80, 214, 60, 10], tr("watermark-step-x")),
        e(VIS_STEP_X, ES_RIGHT as u32, [80, 224, 60, 15]),
        l(44, [144, 214, 60, 10], tr("watermark-step-y")),
        e(VIS_STEP_Y, ES_RIGHT as u32, [144, 224, 60, 15]),
        // Subtab 1: Invisible blind watermark
        b(
            INV_SWITCH,
            [16, 33, 188, 24],
            tr("watermark-invisible-switch"),
        ),
        l(50, [0, 0, 0, 0], ""),
        l(540, [16, 68, 188, 11], tr("watermark-alg-label")),
        b(INV_ALG_DCT, [16, 81, 188, 29], tr("watermark-alg-dct")),
        b(INV_ALG_DWT, [16, 112, 188, 29], tr("watermark-alg-dwt")),
        b(INV_ALG_LSB, [16, 143, 188, 29], tr("watermark-alg-lsb")),
        l(541, [16, 184, 106, 11], tr("watermark-iwm-payload")),
        b(INV_CHIP_DATE, [126, 183, 37, 12], "{date}"),
        b(INV_CHIP_TIME, [167, 183, 37, 12], "{time}"),
        e(INV_PAYLOAD, 0, [16, 197, 188, 15]),
        l(542, [16, 214, 118, 10], tr("watermark-iwm-strength")),
        b(INV_STR_BASE, [17, 225, 34, 13], tr("watermark-str-gentle")),
        b(
            INV_STR_BASE + 1,
            [53, 225, 44, 13],
            tr("watermark-str-standard"),
        ),
        b(
            INV_STR_BASE + 2,
            [99, 225, 34, 13],
            tr("watermark-str-robust"),
        ),
        l(543, [140, 214, 64, 10], tr("watermark-iwm-key")),
        e(INV_KEY, ES_PASSWORD as u32, [140, 223, 64, 15]),
        // Subtab 2: Blind detector
        l(545, [16, 36, 184, 12], tr("watermark-detector-heading")),
        l(546, [16, 51, 184, 12], tr("watermark-detector-note")),
        b(
            DET_CLIP,
            [206, 42, 76, 18],
            tr("watermark-detect-clipboard"),
        ),
        b(DET_FILE, [286, 42, 82, 18], tr("watermark-detect-file")),
        l(544, [16, 84, 165, 11], tr("watermark-iwm-key")),
        e(DET_KEY, ES_PASSWORD as u32, [16, 99, 165, 17]),
        l(DET_STATUS, [203, 86, 165, 13], tr("watermark-detect-idle")),
        l(DET_META, [203, 103, 165, 13], ""),
        l(547, [16, 138, 260, 13], tr("watermark-extracted-label")),
        b(DET_COPY, [298, 136, 70, 16], tr("watermark-detect-copy")),
        e(DET_OUT, ES_READONLY as u32, [16, 156, 352, 78]),
        // Preview stage + Footer
        l(PREVIEW_HDR, [226, 36, 46, 11], tr("watermark-preview")),
        b(INV_LENS_EYE, [275, 34, 42, 14], tr("watermark-lens-eye")),
        b(INV_LENS_XRAY, [319, 34, 48, 14], tr("watermark-lens-xray")),
        (PREVIEW_BOX as u16, 0x82, 0x000D, [226, 52, 142, 182], ""),
        l(INV_LENS_STATUS, [226, 212, 142, 12], ""),
        l(INV_PSNR, [226, 225, 142, 12], ""),
        l(ERR_LABEL, [8, 256, 232, 12], ""),
        l(LOCAL_NOTE, [8, 256, 232, 12], tr("watermark-local-note")),
        b(IDCANCEL.0, [246, 253, 56, 18], tr("common-cancel")),
        b(IDOK.0, [308, 253, 68, 18], tr("common-ok")),
    ]
}

pub(super) unsafe fn sync_visibility(h: HWND, tab: u8, tile_mode: bool) {
    let show = |id: i32, vis: bool| {
        if let Ok(c) = GetDlgItem(Some(h), id) {
            modal_shell::set_child_visible_quiet(c, vis);
        }
    };
    let is_vis = tab == 0;
    let is_inv = tab == 1;
    let is_det = tab == 2;
    for id in [
        VIS_SWITCH,
        40,
        48,
        VIS_PATTERN,
        41,
        46,
        VIS_COLOR_BTN,
        45,
        VIS_SIZE_VAL,
        47,
        VIS_OPACITY_VAL,
    ]
    .into_iter()
    .chain(POS_BASE..POS_BASE + 6)
    .chain(CHIP_BASE..CHIP_BASE + 4)
    .chain(VIS_PRESET_BASE..VIS_PRESET_BASE + 4)
    {
        show(id, is_vis);
    }
    show(49, false);
    show(50, false);
    for id in [42, VIS_ANGLE, 43, VIS_STEP_X, 44, VIS_STEP_Y] {
        show(id, is_vis && tile_mode);
    }
    for id in [
        INV_SWITCH,
        540,
        INV_ALG_DCT,
        INV_ALG_DWT,
        INV_ALG_LSB,
        541,
        INV_CHIP_DATE,
        INV_CHIP_TIME,
        INV_PAYLOAD,
        542,
        INV_STR_BASE,
        INV_STR_BASE + 1,
        INV_STR_BASE + 2,
        543,
        INV_KEY,
    ] {
        show(id, is_inv);
    }
    for &id in DETECTOR_CONTROLS {
        show(id, is_det);
    }
    if let Ok(pv) = GetDlgItem(Some(h), PREVIEW_BOX) {
        let mut r = windows::Win32::Foundation::RECT {
            left: 226,
            top: 52,
            right: 368,
            bottom: if is_inv { 208 } else { 234 },
        };
        if windows::Win32::UI::WindowsAndMessaging::MapDialogRect(h, &mut r).is_ok() {
            let _ = SetWindowPos(
                pv,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS,
            );
        }
    }
    show(PREVIEW_HDR, !is_det);
    show(PREVIEW_BOX, !is_det);
    show(INV_LENS_EYE, is_inv);
    show(INV_LENS_XRAY, is_inv);
    show(INV_LENS_STATUS, is_inv);
    show(INV_PSNR, is_inv);
    show(LOCAL_NOTE, !is_det);
}
