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
    let colors = theme(item.hwndItem).map(|t| t.colors());
    if active || hot {
        let rim = if active {
            colors.map_or_else(accent, |c| c.accent)
        } else {
            colors.map_or(0x6E7A8D, |c| c.dim)
        };
        aa::rounded(dc, rc, d / 2, rim, rim);
        let inside = aa::inset(rc, two);
        aa::rounded(dc, inside, d / 2 - two, backdrop, backdrop);
    } else {
        let rim_rc = aa::inset(rc, (two * 2 - 1).max(1));
        let rim_d = rim_rc.right - rim_rc.left;
        let edge = colors.map_or(0x2E3644, |c| c.edge);
        aa::rounded(dc, rim_rc, rim_d / 2, edge, edge);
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
    let colors = theme(hwnd).map(|t| t.colors());
    let edge = if let Some(c) = colors {
        if active || focused {
            c.accent
        } else if hot {
            c.dim
        } else {
            c.edge
        }
    } else if active {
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
        colors.map_or(if active { 0x252E20 } else { 0x161B23 }, |c| {
            if active || hot {
                c.hot
            } else {
                c.low
            }
        }),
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
    let badge_bg = colors.map_or(0x111610, |c| c.panel);
    let tone = colors.map_or(tone, |c| if active { c.accent } else { c.muted });
    rounded(dc, badge_rect, px(hwnd, 4), badge_bg, badge_bg);
    let weight = bold(dc);
    SetTextColor(
        dc,
        bgr(colors.map_or_else(
            || if active { accent() } else { text_main() },
            |c| if active { c.accent } else { c.text },
        )),
    );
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
    SetTextColor(dc, bgr(colors.map_or(0xA8B3C2, |c| c.muted)));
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
