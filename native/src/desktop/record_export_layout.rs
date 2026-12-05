//! Recording trim/export control geometry and dialog-unit template.
use super::*;
use crate::ui_text::text;

pub(super) const CARDS: [[i32; 4]; 2] = [[10, 28, 284, 78], [10, 112, 284, 75]];
pub(super) const FOOTER_Y: i32 = 223;

/// Compute dialog `(x, y)` near `anchor` inside `work`: prefer adjacent side with `gap` if it fits,
/// otherwise center over `anchor` clamped to `work`. Never strands at `(0, 0)` unless `anchor` is there.
pub(super) fn placement_near_region(
    dlg_w: i32,
    dlg_h: i32,
    anchor: RECT,
    work: RECT,
    gap: i32,
) -> (i32, i32) {
    let w = dlg_w.max(1);
    let h = dlg_h.max(1);
    let min_x = work.left + gap;
    let max_x = (work.right - w - gap).max(min_x);
    let min_y = work.top + gap;
    let max_y = (work.bottom - h - gap).max(min_y);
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
    let work =
        if GetMonitorInfoW(MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            mi.rcWork
        } else {
            anchor
        };
    let (x, y) = placement_near_region(
        dlg.right - dlg.left,
        dlg.bottom - dlg.top,
        anchor,
        work,
        modal_shell::px(hwnd, 10),
    );
    let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE,
    );
}

pub(super) unsafe fn draw_resolution(item: &DRAWITEMSTRUCT, width: u32, height: u32) {
    let p = |n| modal_shell::px(item.hwndItem, n);
    let rect = item.rcItem;
    let mut badge = RECT {
        left: rect.left + p(13),
        top: rect.bottom - p(31),
        right: rect.left + p(128),
        bottom: rect.bottom - p(13),
    };
    let dc = item.hDC;
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    modal_shell::aa::rounded(dc, badge, p(8), 0x10141B, 0x2a313e);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, modal_shell::bgr(0xD6DCE6));
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 {
        SelectObject(dc, HGDIOBJ(font.0 as _));
    }
    let mut value: Vec<_> = format!("{width} × {height}").encode_utf16().collect();
    DrawTextW(
        dc,
        &mut value,
        &mut badge,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let _ = RestoreDC(dc, saved);
}

pub(super) fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let label = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, 0);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let edit = WS_TABSTOP.0 | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32 | ES_RIGHT as u32;
    let owner = SS_OWNERDRAW.0;
    let right = 0x0002;
    let title = text("record-export-title");
    let items = [
        (modal_shell::TITLE_ID, [0, 0, 172, 24], 0x82, owner, title),
        (37, [178, 7, 94, 12], 0x82, right, ""),
        (modal_shell::CLOSE_ID, [278, 4, 20, 16], 0x80, btn, ""),
        (30, [14, 32, 276, 70], 0x82, owner, ""),
        (38, [16, 117, 84, 11], 0x82, 0, text("record-trim-range")),
        (39, [103, 117, 185, 11], 0x82, right, ""),
        (TIMELINE_ID, [16, 131, 272, 14], 0x82, 0x0100, ""),
        (31, [16, 152, 40, 11], 0x82, 0, text("record-trim-start")),
        (32, [58, 149, 88, 17], 0x81, edit, "0"),
        (33, [158, 152, 40, 11], 0x82, 0, text("record-trim-end")),
        (34, [200, 149, 88, 17], 0x81, edit, ""),
        (35, [16, 170, 272, 16], 0x82, 0, ""),
        (
            40,
            [16, 191, 270, 10],
            0x82,
            0,
            text("record-export-format"),
        ),
        (22, [16, 202, 88, 15], 0x80, btn, "MP4 (H.264)"),
        (
            20,
            [108, 202, 88, 15],
            0x80,
            btn,
            text("record-export-webp"),
        ),
        (21, [200, 202, 88, 15], 0x80, btn, text("record-export-gif")),
        (2, [82, 229, 65, 18], 0x80, btn, text("common-cancel")),
        (
            1,
            [153, 229, 141, 18],
            0x80,
            btn,
            text("record-export-confirm"),
        ),
    ];
    v.extend([items.len() as u16, 0, 0, 304, 253, 0, 0]);
    label(&mut v, title);
    v.push(9);
    label(&mut v, "Microsoft YaHei UI");
    for (id, [x, y, w, h], class, style, text) in items {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        dw(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dw(&mut v, 0);
        v.extend([x, y, w, h, id, 0xffff, class]);
        label(&mut v, text);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
