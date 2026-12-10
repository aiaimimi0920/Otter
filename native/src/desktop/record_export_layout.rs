//! Recording interactive trim/export control geometry and dialog-unit template
//! with dynamic badge measurement and full 2-line wrapping summary/validation text.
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
pub(super) const ID_SEG_RESET: u16 = 55;

pub(super) const CARDS: [[i32; 4]; 2] = [[10, 26, 332, 96], [10, 126, 332, 172]];
pub(super) const FOOTER_Y: i32 = 304;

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
    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, 0, 0, flags);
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

pub(super) unsafe fn draw_preview_badges(
    item: &DRAWITEMSTRUCT,
    width: u32,
    height: u32,
    tag: &str,
) {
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
    let dim_txt = format!("{width} × {height}");
    let dim_w = measure_badge_w(dc, item.hwndItem, &dim_txt);
    let tag_w = measure_badge_w(dc, item.hwndItem, tag);
    let bh = p(20);
    let mk = |left, top, right, bottom| RECT {
        left,
        top,
        right,
        bottom,
    };
    let mut badges = [
        (
            mk(
                rect.left + p(10),
                rect.bottom - p(10) - bh,
                (rect.left + p(10) + dim_w).min(rect.right - p(10)),
                rect.bottom - p(10),
            ),
            0xF7F8EF,
            dim_txt,
        ),
        (
            mk(
                (rect.right - p(10) - tag_w).max(rect.left + p(10)),
                rect.top + p(8),
                rect.right - p(10),
                rect.top + p(8) + bh,
            ),
            0xD9FF38,
            tag.to_owned(),
        ),
    ];
    for (badge_rc, fg, label) in &mut badges {
        if label.is_empty() {
            continue;
        }
        modal_shell::aa::rounded(dc, *badge_rc, p(6), 0x090C11, 0x292C31);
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

pub(in crate::desktop::record_entry) fn template() -> Vec<u32> {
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
    let button = |id, rect, caption| (id, rect, 0x80, btn, caption);
    let items: &[(u16, [u16; 4], u16, u32, &str)] = &[
        (modal_shell::TITLE_ID, [0, 0, 198, 22], 0x82, owner, title),
        (37, [202, 5, 118, 13], 0x82, right, ""),
        (modal_shell::CLOSE_ID, [326, 4, 20, 16], 0x80, btn, ""),
        (30, [14, 30, 324, 88], 0x82, owner, ""),
        (38, [16, 130, 86, 12], 0x82, 0, t("record-trim-range")),
        (39, [106, 130, 230, 12], 0x82, right, ""),
        button(ID_PLAY, [16, 145, 64, 16], t("record-preview-play")),
        (TIMELINE_ID, [84, 145, 252, 16], 0x82, 0x0100, ""),
        button(
            ID_SEG_AUTO_IDLE,
            [16, 165, 108, 16],
            t("record-seg-auto-idle"),
        ),
        (ID_SEG_2X, [128, 165, 36, 16], 0x80, btn, "⚡2×"),
        (ID_SEG_4X, [166, 165, 36, 16], 0x80, btn, "⚡4×"),
        (ID_SEG_8X, [204, 165, 36, 16], 0x80, btn, "⚡8×"),
        button(ID_SEG_CUT, [242, 165, 46, 16], t("record-seg-cut")),
        button(ID_SEG_RESET, [290, 165, 46, 16], t("record-seg-reset")),
        (31, [16, 188, 42, 12], 0x82, 0, t("record-trim-start")),
        (32, [60, 185, 100, 16], 0x81, edit_tc, "0"),
        (33, [176, 188, 42, 12], 0x82, 0, t("record-trim-end")),
        (34, [220, 185, 116, 16], 0x81, edit_tc, ""),
        (35, [16, 204, 320, 22], 0x82, 0, ""),
        (40, [16, 230, 60, 13], 0x82, 0, t("record-export-format")),
        (22, [80, 228, 61, 16], 0x80, btn, "MP4 (H.264)"),
        button(ID_FORMAT_APNG, [145, 228, 61, 16], t("record-export-apng")),
        (20, [210, 228, 61, 16], 0x80, btn, t("record-export-webp")),
        (21, [275, 228, 61, 16], 0x80, btn, t("record-export-gif")),
        (48, [16, 249, 60, 13], 0x82, 0, t("record-export-scale")),
        button(ID_SCALE_100, [80, 247, 82, 16], t("record-scale-100")),
        (ID_SCALE_75, [166, 247, 82, 16], 0x80, btn, "75%"),
        (ID_SCALE_50, [252, 247, 84, 16], 0x80, btn, "50%"),
        (ID_AUDIO_NOTE, [16, 265, 320, 13], 0x82, 0, ""),
        (49, [16, 281, 60, 13], 0x82, 0, t("record-export-name")),
        (ID_FILENAME, [80, 278, 256, 16], 0x81, edit_name, ""),
        (2, [16, 309, 66, 19], 0x80, btn, t("record-discard-btn")),
        button(ID_SAVE_AS, [88, 309, 94, 19], t("record-save-as")),
        (1, [188, 309, 148, 19], 0x80, btn, t("record-save-and-copy")),
    ];
    v.extend([items.len() as u16, 0, 0, 352, 334, 0, 0]);
    label(&mut v, title);
    v.push(9);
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
