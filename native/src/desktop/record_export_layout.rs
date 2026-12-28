//! Recording interactive trim/export control geometry and dialog-unit template
//! with a single tool row, two aligned tracks and a grouped settings rail.
use super::*;
use crate::ui_text::text;

pub(in crate::desktop::record_entry) const ID_PLAY: u16 = 41;
pub(super) const ID_FORMAT_APNG: u16 = 23;
pub(super) const ID_SCALE_100: u16 = 42;
pub(super) const ID_SCALE_75: u16 = 43;
pub(super) const ID_SCALE_50: u16 = 44;
pub(super) const ID_FILENAME: u16 = 45;
pub(super) const ID_AUDIO_NOTE: u16 = 46;
pub(super) const ID_SAVE_AS: u16 = 47;
pub(super) const ID_SEG_AUTO_IDLE: u16 = 50;
pub(super) const ID_SEG_2X: u16 = 51;
pub(super) const ID_SEG_4X: u16 = 52;
pub(super) const ID_SEG_8X: u16 = 53;
pub(super) const ID_SEG_CUT: u16 = 54;
pub(super) const ID_SEG_DELETE_SPEED: u16 = 55;
pub(super) const ID_SEG_CLEAR_SPEED: u16 = 56;
pub(super) const ID_REWIND: u16 = 57;
pub(super) const ID_SEEK: u16 = 58;

pub(super) const CARDS: [[i32; 4]; 3] = [[8, 29, 422, 202], [8, 238, 422, 69], [438, 29, 204, 278]];
pub(super) const DIVIDERS: [[i32; 3]; 2] = [[447, 102, 186], [447, 208, 186]];
pub(super) const ID_METADATA: u16 = 37;

pub(super) fn placement_near_region(
    dlg_w: i32,
    dlg_h: i32,
    anchor: RECT,
    work: RECT,
    gap: i32,
) -> (i32, i32) {
    let (w, h) = (dlg_w.max(1), dlg_h.max(1));
    let (min_x, max_x) = (work.left + gap, (work.right - w - gap).max(work.left + gap));
    let (min_y, max_y) = (work.top + gap, (work.bottom - h - gap).max(work.top + gap));
    let cx = ((anchor.left + anchor.right - w) / 2).clamp(min_x, max_x);
    let cy = ((anchor.top + anchor.bottom - h) / 2).clamp(min_y, max_y);
    for (x, y) in [
        (anchor.right + gap, cy),
        (anchor.left - gap - w, cy),
        (cx, anchor.bottom + gap),
        (cx, anchor.top - gap - h),
    ] {
        if x >= work.left && y >= work.top && x + w <= work.right && y + h <= work.bottom {
            return (x, y);
        }
    }
    (cx, cy)
}

pub(super) unsafe fn place_near_anchor(hwnd: HWND, anchor: RECT) {
    let mut dlg = RECT::default();
    if GetWindowRect(hwnd, &mut dlg).is_err() {
        return;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
    let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
        mi.rcWork
    } else {
        anchor
    };
    let (w, h) = (dlg.right - dlg.left, dlg.bottom - dlg.top);
    let (x, y) = placement_near_region(w, h, anchor, work, modal_shell::px(hwnd, 10));
    let flags = SWP_NOSIZE | SWP_NOACTIVATE;
    let _ = SetWindowPos(hwnd, Some(HWND_TOP), x, y, 0, 0, flags);
}

// Both tracks use the same rounded selection handles without changing their time axis.
pub(super) unsafe fn draw_clip(dc: HDC, bar: HWND, rc: RECT, fill: u32, edge: u32, selected: bool) {
    let px = |n| modal_shell::px(bar, n);
    if selected && rc.right - rc.left >= px(26) {
        modal_shell::aa::rounded(dc, rc, px(5), edge, edge);
        let inner = RECT {
            left: rc.left + px(5),
            right: rc.right - px(5),
            top: rc.top + 1,
            bottom: rc.bottom - 1,
        };
        modal_shell::aa::fill(dc, inner, fill);
    } else {
        modal_shell::aa::rounded(dc, rc, px(5), fill, edge);
    }
}

unsafe fn measure_badge_w(dc: HDC, hwnd: HWND, label: &str) -> i32 {
    let mut wide: Vec<u16> = label.encode_utf16().collect();
    let mut calc = RECT::default();
    DrawTextW(
        dc,
        &mut wide,
        &mut calc,
        DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
    );
    let max_w = modal_shell::px(hwnd, 240);
    (calc.right - calc.left + modal_shell::px(hwnd, 18))
        .max(modal_shell::px(hwnd, 64))
        .min(max_w)
}

pub(super) unsafe fn draw_preview_badges(item: &DRAWITEMSTRUCT, dim_txt: String, tag: &str) {
    let p = |n| modal_shell::px(item.hwndItem, n);
    let rect = item.rcItem;
    let dc = item.hDC;
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    SetBkMode(dc, TRANSPARENT);
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 {
        SelectObject(dc, HGDIOBJ(font.0 as _));
    }

    let dim_w = measure_badge_w(dc, item.hwndItem, &dim_txt);
    let tag_w = measure_badge_w(dc, item.hwndItem, tag);
    let bh = p(20);
    let mk = |left, top, right, bottom| RECT {
        left,
        top,
        right,
        bottom,
    };
    let c = crate::desktop::strip_theme::current().colors();
    let mut badges = [
        (
            mk(
                rect.left + p(10),
                rect.bottom - p(10) - bh,
                (rect.left + p(10) + dim_w).min(rect.right - p(10)),
                rect.bottom - p(10),
            ),
            c.text,
            dim_txt,
        ),
        (
            mk(
                (rect.right - p(10) - tag_w).max(rect.left + p(10)),
                rect.bottom - p(10) - bh,
                rect.right - p(10),
                rect.bottom - p(10),
            ),
            c.accent,
            tag.to_owned(),
        ),
    ];
    for (badge_rc, fg, label) in &mut badges {
        if label.is_empty() {
            continue;
        }
        modal_shell::aa::rounded(dc, *badge_rc, p(6), c.low, c.line);
        SetTextColor(dc, modal_shell::bgr(*fg));
        let mut wide: Vec<_> = label.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut wide,
            badge_rc,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
    let _ = RestoreDC(dc, saved);
}

// Keep the preview, tracks and slider hit targets on the same DLU grid. On small
// work areas choose a compact dialog font before Windows maps the template.
pub(super) fn font_points(work: RECT, dpi: u32) -> u16 {
    let dip = |px: i32| i64::from(px) * 96 / i64::from(dpi.max(96));
    let (w, h) = (dip(work.right - work.left), dip(work.bottom - work.top));
    if w >= 1150 && h >= 680 {
        9
    } else if w >= 990 && h >= 600 {
        8
    } else {
        7
    }
}

pub(super) unsafe fn template_for_anchor(anchor: Option<RECT>) -> Vec<u32> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    if let Some(region) = anchor {
        let monitor = MonitorFromRect(&region, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dx, mut dy) = (96, 96);
        if GetMonitorInfoW(monitor, &mut info).as_bool()
            && GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
        {
            return template_with_points(font_points(info.rcWork, dx));
        }
    }
    template()
}

pub(in crate::desktop::record_entry) fn template() -> Vec<u32> {
    template_with_points(9)
}

fn template_with_points(points: u16) -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let label = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, 0);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let edit_tc = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32 | ES_RIGHT as u32;
    let edit_name = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    let owner = SS_OWNERDRAW.0;
    let right = 0x0002;
    let t = text;
    let title = t("record-export-title");
    let title_w = if title.is_ascii() { 92 } else { 58 };
    let button = |id, rect, caption| (id, rect, 0x80, btn, caption);
    let items: &[(u16, [u16; 4], u16, u32, &str)] = &[
        (
            modal_shell::TITLE_ID,
            [0, 0, title_w, 23],
            0x82,
            owner,
            title,
        ),
        (ID_METADATA, [title_w + 2, 0, 265, 23], 0x82, owner, ""),
        (modal_shell::CLOSE_ID, [618, 4, 20, 16], 0x80, btn, ""),
        (30, [16, 36, 406, 159], 0x82, owner | 0x0100, ""),
        (ID_SEEK, [16, 196, 406, 10], 0x82, 0x0100, ""),
        // One tab-ordered row: transport, trim/speed, then camera tools.
        button(ID_PLAY, [16, 207, 20, 17], t("record-preview-play")),
        button(ID_REWIND, [38, 207, 20, 17], t("record-rewind")),
        button(ID_SEG_CUT, [65, 207, 20, 17], t("record-seg-cut")),
        button(
            ID_SEG_AUTO_IDLE,
            [87, 207, 20, 17],
            t("record-seg-auto-idle"),
        ),
        button(ID_SEG_2X, [112, 208, 19, 15], "2×"),
        button(ID_SEG_4X, [132, 208, 19, 15], "4×"),
        button(ID_SEG_8X, [152, 208, 19, 15], "8×"),
        button(
            ID_SEG_DELETE_SPEED,
            [176, 207, 20, 17],
            t("record-seg-delete-speed"),
        ),
        button(
            ID_SEG_CLEAR_SPEED,
            [198, 207, 20, 17],
            t("record-seg-clear-speed"),
        ),
        button(
            zoom_ui::ID_ZOOM_AUTO,
            [229, 207, 20, 17],
            t("record-zoom-auto"),
        ),
        button(
            zoom_ui::ID_ZOOM_RIGHT,
            [251, 207, 20, 17],
            t("record-zoom-right"),
        ),
        button(zoom_ui::ID_ZOOM_S15, [276, 208, 25, 15], "1.5×"),
        button(zoom_ui::ID_ZOOM_S18, [302, 208, 25, 15], "1.8×"),
        button(zoom_ui::ID_ZOOM_S22, [328, 208, 25, 15], "2.2×"),
        button(zoom_ui::ID_ZOOM_S25, [354, 208, 25, 15], "2.5×"),
        button(
            zoom_ui::ID_ZOOM_DELETE,
            [382, 207, 19, 17],
            t("record-zoom-delete"),
        ),
        button(
            zoom_ui::ID_ZOOM_CLEAR,
            [403, 207, 19, 17],
            t("record-zoom-clear"),
        ),
        // Track labels don't consume any of the shared time axis.
        (38, [13, 244, 17, 18], 0x82, owner, t("record-trim-range")),
        (TIMELINE_ID, [34, 244, 388, 18], 0x82, 0x0100, ""),
        (92, [13, 266, 17, 16], 0x82, owner, t("record-export-scale")),
        (zoom_ui::ID_ZOOM_TRACK, [34, 266, 388, 16], 0x82, 0x0100, ""),
        (31, [16, 289, 22, 11], 0x82, 0, t("record-trim-start")),
        (32, [39, 286, 58, 15], 0x81, edit_tc, "0"),
        (33, [105, 289, 22, 11], 0x82, 0, t("record-trim-end")),
        (34, [128, 286, 58, 15], 0x81, edit_tc, ""),
        (35, [194, 286, 179, 16], 0x82, 0x0200, ""),
        button(2, [379, 286, 43, 15], t("record-discard-btn")),
        // Camera, backdrop, and output rail. Dividers sit outside the hit targets.
        button(
            beautify_ui::ID_B_SMOOTH_CURSOR,
            [447, 36, 186, 16],
            t("record-smooth-cursor-btn"),
        ),
        button(
            beautify_ui::ID_PIP_SHRINK,
            [447, 56, 186, 16],
            t("record-zoom-pip"),
        ),
        (
            beautify_ui::PIP_LABEL,
            [447, 79, 42, 12],
            0x82,
            0,
            t("record-pip-size"),
        ),
        (beautify_ui::PIP_VALUE, [564, 79, 29, 12], 0x82, right, ""),
        button(
            beautify_ui::ID_PIP_RESET,
            [599, 77, 34, 15],
            t("record-pip-reset"),
        ),
        button(
            beautify_ui::ID_B_ENABLE,
            [447, 107, 186, 16],
            t("record-beautify-btn"),
        ),
        (72, [447, 126, 28, 17], 0x80, btn, ""),
        (73, [479, 126, 28, 17], 0x80, btn, ""),
        (74, [511, 126, 28, 17], 0x80, btn, ""),
        (75, [543, 126, 28, 17], 0x80, btn, ""),
        (76, [575, 126, 27, 17], 0x80, btn, ""),
        (77, [606, 126, 27, 17], 0x80, btn, ""),
        (93, [447, 151, 32, 12], 0x82, 0, t("beautify-ratio-label")),
        button(78, [485, 148, 31, 14], t("record-ratio-original")),
        button(79, [517, 148, 29, 14], "16:9"),
        button(80, [547, 148, 27, 14], "4:3"),
        button(81, [575, 148, 27, 14], "1:1"),
        button(82, [603, 148, 30, 14], "9:16"),
        (
            89,
            [447, 167, 35, 12],
            0x82,
            0,
            t("preferences-beautify-pad"),
        ),
        (
            90,
            [447, 180, 35, 12],
            0x82,
            0,
            t("preferences-beautify-rad"),
        ),
        (
            91,
            [447, 193, 35, 12],
            0x82,
            0,
            t("preferences-beautify-shadow"),
        ),
        (beautify_ui::PAD_VALUE, [610, 167, 23, 12], 0x82, right, ""),
        (beautify_ui::RAD_VALUE, [610, 180, 23, 12], 0x82, right, ""),
        (beautify_ui::SHD_VALUE, [610, 193, 23, 12], 0x82, right, ""),
        (40, [447, 217, 36, 12], 0x82, 0, t("record-export-format")),
        button(22, [495, 214, 32, 14], "MP4"),
        button(20, [528, 214, 36, 14], t("record-export-webp")),
        button(21, [565, 214, 30, 14], t("record-export-gif")),
        button(ID_FORMAT_APNG, [596, 214, 37, 14], t("record-export-apng")),
        (48, [447, 235, 36, 12], 0x82, 0, t("record-export-scale")),
        button(ID_SCALE_100, [521, 232, 38, 14], t("record-scale-100")),
        button(ID_SCALE_75, [560, 232, 36, 14], "75%"),
        button(ID_SCALE_50, [597, 232, 36, 14], "50%"),
        (49, [447, 255, 37, 12], 0x82, 0, t("record-export-name")),
        (ID_FILENAME, [485, 251, 148, 17], 0x81, edit_name, ""),
        (ID_AUDIO_NOTE, [447, 270, 186, 11], 0x82, 0, ""),
        button(ID_SAVE_AS, [447, 282, 53, 19], t("record-save-as")),
        button(1, [505, 282, 128, 19], t("record-save-and-copy")),
    ];
    v.extend([items.len() as u16, 0, 0, 650, 314, 0, 0]);
    label(&mut v, title);
    v.push(points);
    label(&mut v, "Microsoft YaHei UI");
    for &(id, [x, y, w, h], class, style, txt) in items {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        dw(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dw(&mut v, 0);
        v.extend([x, y, w, h, id, 0xffff, class]);
        label(&mut v, txt);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
