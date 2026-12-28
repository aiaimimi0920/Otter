//! Header and close label share the modal owner’s backdrop and focus policy.
use super::*;
pub(in crate::desktop) unsafe fn draw_header(modal: HWND, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        let rc = item.rcItem;
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let colors = theme(modal).map(|t| t.colors());
        SetDCBrushColor(dc, bgr(colors.map_or(BG_HEADER, |c| c.panel)));
        FillRect(dc, &rc, brush);

        let dot = px(modal, 7);
        let left_pad = px(modal, 10);
        let cy = (rc.top + rc.bottom) / 2;
        rounded(
            dc,
            RECT {
                left: rc.left + left_pad,
                top: cy - dot / 2,
                right: rc.left + left_pad + dot,
                bottom: cy + (dot + 1) / 2,
            },
            dot / 2,
            colors.map_or_else(accent, |c| c.accent),
            colors.map_or_else(accent, |c| c.accent),
        );

        let old_font = select_ui_font(dc, modal);
        let weight = bold(dc);
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, bgr(colors.map_or_else(text_main, |c| c.text)));
        let mut buf = [0u16; 160];
        let mut n = GetWindowTextW(item.hwndItem, &mut buf) as usize;
        if n == 0 {
            n = GetWindowTextW(modal, &mut buf) as usize;
        }
        let mut text_rc = rc;
        text_rc.left += left_pad + dot + px(modal, 8);
        text_rc.right -= px(modal, 6);
        DrawTextW(
            dc,
            &mut buf[..n],
            &mut text_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        restore_bold(dc, weight);
        let _ = SelectObject(dc, old_font);
        Ok(())
    });
}

pub(in crate::desktop) unsafe fn draw_close(item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        let rc = item.rcItem;
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let theme = theme(item.hwndItem);
        SetDCBrushColor(dc, bgr(theme.map_or(BG_HEADER, |t| t.colors().panel)));
        FillRect(dc, &rc, brush);
        let hot = is_hot(item);
        let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        if hot || pressed {
            let r = px(item.hwndItem, 4);
            let fill = if pressed { 0x4A1D24 } else { 0x2A2229 };
            let fill = theme.map_or(fill, |t| {
                if pressed {
                    t.colors().down
                } else {
                    t.colors().hot
                }
            });
            rounded(
                dc,
                RECT {
                    left: rc.left + 2,
                    top: rc.top + 2,
                    right: rc.right - 2,
                    bottom: rc.bottom - 2,
                },
                r,
                fill,
                fill,
            );
        }
        let old_font = select_ui_font(dc, item.hwndItem);
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(
            dc,
            bgr(if let Some(t) = theme {
                if hot || pressed {
                    neuro_mini_ui::theme::Feedback::Danger.ink(t)
                } else {
                    t.colors().muted
                }
            } else if hot || pressed {
                0xFF8A8A
            } else {
                text_muted()
            }),
        );
        let mut glyph = [0x2715u16]; // '✕'
        let mut b = rc;
        DrawTextW(
            dc,
            &mut glyph,
            &mut b,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        let _ = SelectObject(dc, old_font);
        Ok(())
    });
}
