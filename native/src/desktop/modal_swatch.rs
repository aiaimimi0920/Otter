//! Shared circular color swatches and selectable two-line algorithm cards for dark modals.
use super::*;

unsafe fn swatch_frame(
    dc: HDC,
    item: &DRAWITEMSTRUCT,
    active: bool,
    hot: bool,
    backdrop: u32,
) -> RECT {
    let r = item.rcItem;
    let d = px(item.hwndItem, 28)
        .min(r.right - r.left)
        .min(r.bottom - r.top)
        & !1;
    let rc = RECT {
        left: (r.left + r.right - d) / 2,
        top: (r.top + r.bottom - d) / 2,
        right: (r.left + r.right - d) / 2 + d,
        bottom: (r.top + r.bottom - d) / 2 + d,
    };
    let two = px(item.hwndItem, 2);
    if active || hot {
        let rim = if active { accent() } else { 0x6E7A8D };
        aa::rounded(dc, rc, d / 2, rim, rim);
        let inside = aa::inset(rc, two);
        aa::rounded(dc, inside, d / 2 - two, backdrop, backdrop);
    } else {
        let rim_rc = aa::inset(rc, (two * 2 - 1).max(1));
        let rim_d = rim_rc.right - rim_rc.left;
        aa::rounded(dc, rim_rc, rim_d / 2, 0x2E3644, 0x2E3644);
    }
    aa::inset(rc, two * 2)
}

pub(super) unsafe fn paint_swatch(
    dc: HDC,
    item: &DRAWITEMSTRUCT,
    colors: [u32; 2],
    checker: bool,
    active: bool,
    hot: bool,
    backdrop: u32,
) {
    let inner = swatch_frame(dc, item, active, hot, backdrop);
    aa::swatch(dc, inner, colors[0], colors[1], checker);
}

pub(super) unsafe fn paint_adaptive_swatch(
    dc: HDC,
    item: &DRAWITEMSTRUCT,
    active: bool,
    hot: bool,
    backdrop: u32,
) {
    let inner = swatch_frame(dc, item, active, hot, backdrop);
    aa::adaptive_swatch(dc, inner);
}

pub(super) unsafe fn paint_algorithm(
    dc: HDC,
    item: &DRAWITEMSTRUCT,
    active: bool,
    detail: &str,
    badge: &str,
    tone: u32,
    hot: bool,
    focused: bool,
) {
    let rc = item.rcItem;
    let hwnd = item.hwndItem;
    let edge = if active {
        accent()
    } else if hot || focused {
        0x3C4657
    } else {
        0x2A313D
    };
    rounded(
        dc,
        rc,
        px(hwnd, 5),
        if active { 0x252E20 } else { 0x161B23 },
        edge,
    );
    let font = select_ui_font(dc, hwnd);
    SetBkMode(dc, TRANSPARENT);
    let mut title = [0u16; 128];
    let n = GetWindowTextW(hwnd, &mut title) as usize;
    let inside = aa::inset(rc, px(hwnd, 7));
    let row = RECT {
        top: rc.top + px(hwnd, 4),
        bottom: rc.top + px(hwnd, 21),
        ..inside
    };
    let badge_rect = RECT {
        left: row.right - px(hwnd, 64),
        ..row
    };
    rounded(dc, badge_rect, px(hwnd, 4), 0x111610, 0x111610);
    let weight = bold(dc);
    SetTextColor(dc, bgr(if active { accent() } else { text_main() }));
    DrawTextW(
        dc,
        &mut title[..n],
        &mut RECT {
            right: badge_rect.left - px(hwnd, 5),
            ..row
        },
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    restore_bold(dc, weight);
    SetTextColor(dc, bgr(tone));
    DrawTextW(
        dc,
        &mut badge.encode_utf16().collect::<Vec<_>>(),
        &mut { badge_rect },
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SetTextColor(dc, bgr(0xA8B3C2));
    DrawTextW(
        dc,
        &mut detail.encode_utf16().collect::<Vec<_>>(),
        &mut RECT {
            top: row.bottom + px(hwnd, 2),
            bottom: rc.bottom - px(hwnd, 3),
            ..inside
        },
        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
    );
    let _ = SelectObject(dc, font);
}
