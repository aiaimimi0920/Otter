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
    Some(zones(x, y, dpi))
}

fn zones(x: i32, y: i32, dpi: u32) -> [RECT; 4] {
    let scale = |v| crate::capture_loupe_layout::scale(v, dpi);
    let h = scale(34);
    [(0, 354), (170, 216), (242, 319), (319, 354)].map(|(l, r)| RECT {
        left: x + scale(l),
        right: x + scale(r),
        top: y,
        bottom: y + h,
    })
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
    let Some(bounds) = layout(s) else {
        return;
    };
    let Some(r) = s.model.get().rect else { return };
    let v = s.delay.get();
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(s.outline.get()).max(96);
    let dims = format!("{} × {}", r.right - r.left, r.bottom - r.top);
    paint_bar(dc, bounds, dpi, &dims, v);
}

unsafe fn paint_bar(
    dc: HDC,
    [bar, field, ok, cancel]: [RECT; 4],
    dpi: u32,
    dims: &str,
    v: Seconds,
) {
    use neuro_mini_ui::theme::{Face, Interaction};
    let theme = crate::desktop::strip_theme::current();
    let c = theme.colors();
    let scale = |n| crate::capture_loupe_layout::scale(n, dpi);
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(dc, bgr(c.panel));
    FillRect(dc, &bar, brush);
    SetDCBrushColor(dc, bgr(c.accent));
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
    let (sep, prompt) = (" │ ", tr("delay-input"));
    let (w0, w1, w2) = (
        text_width(dc, dims),
        text_width(dc, sep),
        text_width(dc, prompt),
    );
    let mut x = bar.left + ((field.left - bar.left - (w0 + w1 + w2)) / 2).max(scale(6));
    for (part, width, rgb) in [
        (dims, w0, c.accent),
        (sep, w1, c.edge),
        (prompt, w2, c.text),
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
    let face = if v.selected {
        Face::Segment { selected: true }
    } else {
        Face::Field { invalid: false }
    };
    let field_style = theme.style(face, Interaction::Idle, false);
    rounded(dc, inner, rad, field_style.fill, c.accent);
    draw_label(dc, inner, &v.n.to_string(), field_style.ink, DT_CENTER);
    draw_label(
        dc,
        rect(field.right, bar.top, ok.left, bar.bottom),
        tr("delay-unit"),
        c.text,
        DT_CENTER,
    );
    let ok_rc = rect(
        ok.left + hpad,
        ok.top + vpad,
        ok.right - hpad,
        ok.bottom - vpad,
    );
    let primary = theme.style(Face::Primary, Interaction::Idle, false);
    rounded(dc, ok_rc, rad, primary.fill, primary.edge);
    draw_label(
        dc,
        ok_rc,
        &format!("{} ↵", tr("delay-accept")),
        primary.ink,
        DT_CENTER,
    );
    let cancel_rc = rect(
        cancel.left + vpad,
        cancel.top + vpad,
        cancel.right - vpad,
        cancel.bottom - vpad,
    );
    rounded(dc, cancel_rc, rad, c.control, c.edge);
    draw_label(dc, cancel_rc, "✕", c.text, DT_CENTER);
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
        unsafe {
            check_bar(d);
        }
    }

    unsafe fn check_bar(v: Seconds) {
        use crate::desktop::strip_theme::{current, publish, samples};
        use neuro_mini_ui::theme::Preference;
        use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
        for (mode, dpi, name) in [
            (Preference::Light, 144, "delay-light"),
            (Preference::Dark, 144, "delay-dark"),
            (Preference::Dark, 96, "delay-96"),
        ] {
            publish(mode);
            let bounds = zones(0, 0, dpi);
            let size = D2D_SIZE_U {
                width: bounds[0].right as u32,
                height: bounds[0].bottom as u32,
            };
            let bitmap = crate::software_dib::Bitmap::new(size).unwrap();
            paint_bar(bitmap.dc(), bounds, dpi, "1920 × 1080", v);
            GdiFlush().ok().unwrap();
            let pixels = bitmap.pixels();
            let check = |x: i32, y: i32, rgb: u32| {
                let [b, g, r, _] = pixels[(y * size.width as i32 + x) as usize];
                assert_eq!(u32::from_be_bytes([0, r, g, b]), rgb, "{name} at {x},{y}");
            };
            let colors = current().colors();
            check(3, 3, colors.panel);
            check(0, 0, colors.accent);
            samples::save_pixels(name, size, &pixels);
        }
    }
}
