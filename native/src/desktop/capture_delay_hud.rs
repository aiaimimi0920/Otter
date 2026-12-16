//! Selector-owned seconds editing. No extra focus, capture or timer owner.
use super::*;
use crate::{
    desktop::{
        capture_countdown::SECONDS,
        modal_shell::{aa::rounded, bgr},
    },
    ui_text::text as tr,
};
use windows::Win32::UI::WindowsAndMessaging as wm;
#[derive(Clone, Copy)]
pub(super) struct Seconds {
    n: u32,
    selected: bool,
}
impl Default for Seconds {
    fn default() -> Self {
        Self {
            n: SECONDS.get(),
            selected: true,
        }
    }
}
impl Seconds {
    fn edit(&mut self, key: usize) -> bool {
        match key {
            0x30..=0x39 | 0x60..=0x69 => {
                let d = (key & 15) as u32;
                if self.selected && d == 0 {
                    return true;
                }
                if self.selected {
                    self.n = d
                } else if self.n < 10 {
                    self.n = (self.n * 10 + d).max(1)
                }
                self.selected = false;
            }
            8 => {
                self.selected = self.n < 10;
                self.n = (self.n / 10).max(1);
            }
            0x26 | 0x28 => {
                self.n = if key == 0x26 {
                    (self.n + 1).min(99)
                } else {
                    self.n.saturating_sub(1).max(1)
                };
                self.selected = true;
            }
            _ => return false,
        }
        true
    }
}
unsafe fn layout(s: &Selection) -> Option<[RECT; 4]> {
    if s.purpose != Purpose::Delayed || !s.adjusting.get() {
        return None;
    }
    let r = s.model.get().rect?;
    let p = POINT {
        x: r.left + s.origin.x,
        y: r.top + s.origin.y,
    };
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut m)
        .ok()
        .ok()?;
    let a = m.rcWork;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(s.outline.get()).max(96);
    let scale = |v| crate::capture_loupe_layout::scale(v, dpi);
    let (w, h) = (scale(354), scale(34));
    let x = p.x.clamp(a.left, (a.right - w).max(a.left)) - s.origin.x;
    let y = if p.y - h - scale(6) >= a.top {
        p.y - h - scale(6)
    } else {
        p.y + scale(6)
    };
    let y = y.clamp(a.top, (a.bottom - h).max(a.top)) - s.origin.y;
    Some(
        [(0, 354), (170, 216), (242, 319), (319, 354)].map(|(l, r)| RECT {
            left: x + scale(l),
            right: x + scale(r),
            top: y,
            bottom: y + h,
        }),
    )
}
pub(super) unsafe fn handle(s: &Selection, msg: u32, wp: WPARAM, p: POINT) -> bool {
    if !s.adjusting.get() || s.model.get().is_dragging() {
        return false;
    }
    let mut v = s.delay.get();
    match msg {
        WM_KEYDOWN if wp.0 == 13 => {}
        wm::WM_KEYDOWN | wm::WM_MOUSEWHEEL => {
            let key = if msg == WM_MOUSEWHEEL {
                if (wp.0 >> 16) as i16 > 0 {
                    38
                } else {
                    40
                }
            } else {
                wp.0
            };
            if !v.edit(key) {
                return false;
            }
            s.delay.set(v);
            s.redraw();
            return true;
        }
        WM_LBUTTONDOWN => {
            let Some([bar, field, ok, cancel]) = layout(s) else {
                return false;
            };
            let hit = |r: RECT| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
            if !hit(bar) {
                return false;
            }
            if hit(cancel) {
                s.done.set(true);
                return true;
            }
            if hit(field) {
                v.selected = true;
                s.delay.set(v);
                s.redraw()
            }
            if !hit(ok) {
                return true;
            }
        }
        _ => return false,
    }
    if s.model
        .get()
        .rect
        .is_some_and(|r| r.right > r.left && r.bottom > r.top)
    {
        SECONDS.set(v.n);
        s.accepted.set(true);
        s.done.set(true);
    }
    true
}
fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
unsafe fn draw_label(dc: HDC, mut rc: RECT, text: &str, rgb: u32, align: DRAW_TEXT_FORMAT) {
    SetTextColor(dc, bgr(rgb));
    DrawTextW(
        dc,
        &mut text.encode_utf16().collect::<Vec<_>>(),
        &mut rc,
        align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}
unsafe fn text_width(dc: HDC, text: &str) -> i32 {
    let mut rc = RECT::default();
    DrawTextW(
        dc,
        &mut text.encode_utf16().collect::<Vec<_>>(),
        &mut rc,
        DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
    );
    rc.right - rc.left
}
pub(super) unsafe fn paint(s: &Selection, dc: HDC) {
    let Some([bar, field, ok, cancel]) = layout(s) else {
        return;
    };
    let Some(r) = s.model.get().rect else { return };
    let v = s.delay.get();
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(s.outline.get()).max(96);
    let scale = |n| crate::capture_loupe_layout::scale(n, dpi);
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(dc, bgr(0x0e1218));
    FillRect(dc, &bar, brush);
    SetDCBrushColor(dc, bgr(0xd9ff38));
    FrameRect(dc, &bar, brush);
    let font = CreateFontW(
        -scale(12).max(10),
        0,
        0,
        0,
        FW_SEMIBOLD.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
        w!("Microsoft YaHei UI"),
    );
    let font_obj = if font.is_invalid() {
        GetStockObject(DEFAULT_GUI_FONT)
    } else {
        HGDIOBJ(font.0)
    };
    let old_font = SelectObject(dc, font_obj);
    SetBkMode(dc, TRANSPARENT);
    let dims = format!("{} × {}", r.right - r.left, r.bottom - r.top);
    let (sep, prompt) = (" │ ", tr("delay-input"));
    let (w0, w1, w2) = (
        text_width(dc, &dims),
        text_width(dc, sep),
        text_width(dc, prompt),
    );
    let mut x = bar.left + ((field.left - bar.left - (w0 + w1 + w2)) / 2).max(scale(6));
    for (part, width, rgb) in [
        (dims.as_str(), w0, 0xd9ff38),
        (sep, w1, 0x344052),
        (prompt, w2, 0xc5d0df),
    ] {
        let rc = rect(
            x,
            bar.top,
            (x + width).min(field.left - scale(3)),
            bar.bottom,
        );
        if rc.right > rc.left {
            draw_label(dc, rc, part, rgb, DT_LEFT);
        }
        x += width;
    }
    let (vpad, hpad, rad) = (scale(5), scale(3), scale(4));
    let inner = rect(
        field.left,
        field.top + vpad,
        field.right,
        field.bottom - vpad,
    );
    let (f_bg, f_bd) = if v.selected {
        (0x233216, 0xd9ff38)
    } else {
        (0x18222c, 0x8fb324)
    };
    rounded(dc, inner, rad, f_bg, f_bd);
    draw_label(dc, inner, &v.n.to_string(), 0xd9ff38, DT_CENTER);
    draw_label(
        dc,
        rect(field.right, bar.top, ok.left, bar.bottom),
        tr("delay-unit"),
        0xc5d0df,
        DT_CENTER,
    );
    let ok_rc = rect(
        ok.left + hpad,
        ok.top + vpad,
        ok.right - hpad,
        ok.bottom - vpad,
    );
    rounded(dc, ok_rc, rad, 0xd9ff38, 0xd9ff38);
    draw_label(
        dc,
        ok_rc,
        &format!("{} ↵", tr("delay-accept")),
        0x10140c,
        DT_CENTER,
    );
    let cancel_rc = rect(
        cancel.left + vpad,
        cancel.top + vpad,
        cancel.right - vpad,
        cancel.bottom - vpad,
    );
    rounded(dc, cancel_rc, rad, 0x1d232d, 0x354052);
    draw_label(dc, cancel_rc, "✕", 0xc5d0df, DT_CENTER);
    let _ = SelectObject(dc, old_font);
    if !font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delay_edits_replace_append_bound_and_cancel() {
        let mut d = Seconds::default();
        for (k, v) in [
            (49, 1),
            (48, 10),
            (8, 1),
            (57, 19),
            (38, 20),
            (57, 9),
            (57, 99),
            (38, 99),
            (40, 98),
        ] {
            assert!(d.edit(k));
            assert_eq!(d.n, v);
        }
        assert!(!d.edit(27));
        assert_eq!(SECONDS.get(), 3);
    }
}
