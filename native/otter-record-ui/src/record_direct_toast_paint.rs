//! Direct-save toast geometry and DPI-scaled Pin-Strip-styled action presentation.
use super::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

pub unsafe fn compute_bounds(anchor: RECT, hint: HWND, animation: bool) -> (i32, i32, i32, i32) {
    use otter_core::quick_access_model::scale_dip;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if GetMonitorInfoW(monitor, &mut mi).as_bool() {
        mi.rcWork
    } else {
        RECT {
            right: GetSystemMetrics(SM_CXSCREEN).max(640),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(480),
            ..Default::default()
        }
    };
    // The recording and its owner may be on displays with different scaling.
    let (mut dx, mut dy) = (96, 96);
    let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() {
        dx
    } else {
        GetDpiForWindow(hint)
    }
    .clamp(96, 768);
    let m = scale_dip(16, dpi);
    let w = scale_dip(if animation { 460 } else { 376 }, dpi)
        .min((work.right - work.left - 2 * m).max(1));
    let h = scale_dip(78, dpi).min((work.bottom - work.top - 2 * m).max(1));
    let (x, y) = crate::toast_position(work, dpi, w, h, m);
    (x, y, w, h)
}

unsafe fn make_toast_font(dpi: u32, weight: i32) -> HFONT {
    let dpi = dpi as i32;
    let mut lf = LOGFONTW::default();
    let _ = GetObjectW(
        GetStockObject(DEFAULT_GUI_FONT),
        std::mem::size_of::<LOGFONTW>() as i32,
        Some((&mut lf as *mut LOGFONTW).cast()),
    );
    lf.lfHeight = -((12 * dpi + 48) / 96).max(1);
    lf.lfWeight = weight;
    lf.lfFaceName = [0; 32];
    for (dst, src) in lf
        .lfFaceName
        .iter_mut()
        .zip("Microsoft YaHei UI".encode_utf16())
    {
        *dst = src;
    }
    CreateFontIndirectW(&lf)
}

unsafe fn select_toast_font(st: &mut ToastState, dc: HDC, hwnd: HWND) -> HGDIOBJ {
    let dpi = GetDpiForWindow(hwnd).max(96);
    if st.font_dpi != dpi || st.font.is_invalid() {
        if !st.font.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(st.font.0));
        }
        st.font_dpi = dpi;
        st.font = make_toast_font(dpi, 500);
    }
    let obj = if !st.font.is_invalid() {
        HGDIOBJ(st.font.0)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    SelectObject(dc, obj)
}

unsafe fn layout_buttons(h: HWND, rc: RECT, animation: bool) -> [RECT; 4] {
    let (pad, gap) = (modal_shell::px(h, 12), modal_shell::px(h, 6));
    let (top, bot) = (
        rc.bottom - modal_shell::px(h, 34),
        rc.bottom - modal_shell::px(h, 8),
    );
    let count = if animation { 4 } else { 3 };
    let bw = ((rc.right - rc.left - pad * 2 - gap * (count - 1)) / count).max(1);
    std::array::from_fn(|i| {
        let i = i as i32;
        if i >= count {
            return RECT::default();
        }
        let left = pad + i * (bw + gap);
        RECT {
            left,
            top,
            right: if i == count - 1 {
                rc.right - pad
            } else {
                left + bw
            },
            bottom: bot,
        }
    })
}

unsafe fn draw_txt(dc: HDC, mut rc: RECT, txt: &str, rgb: u32, flags: DRAW_TEXT_FORMAT) {
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, modal_shell::bgr(rgb));
    let mut w: Vec<u16> = txt.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut w,
        &mut rc,
        flags | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

pub(super) unsafe fn paint(h: HWND, dc: HDC, st: &mut ToastState) {
    let mut rc = RECT::default();
    if GetClientRect(h, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    st.btns = layout_buttons(h, rc, st.animation);
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        use neuro_mini_ui::theme::{Face, Feedback, Interaction};
        let t = crate::strip_theme::current();
        let c = t.colors();
        aa::fill(mem, rc, c.edge);
        aa::fill(mem, aa::inset(rc, 1), c.panel);
        let old = select_toast_font(st, mem, h);
        let pad = modal_shell::px(h, 12);
        let name = st
            .path
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("Recording");
        let title = ui_text::format1("record-toast-saved", "name", name);
        let size_str = format_bytes_human(st.bytes);
        let mut sz_wide: Vec<u16> = size_str.encode_utf16().collect();
        let mut sz_calc = RECT::default();
        DrawTextW(
            mem,
            &mut sz_wide,
            &mut sz_calc,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let sz_w = (sz_calc.right - sz_calc.left + modal_shell::px(h, 8))
            .max(modal_shell::px(h, 56))
            .min(modal_shell::px(h, 112));
        let top_rc = RECT {
            left: pad,
            top: modal_shell::px(h, 8),
            right: (rc.right - pad - sz_w - modal_shell::px(h, 6)).max(pad + 24),
            bottom: modal_shell::px(h, 32),
        };
        let sz_rc = RECT {
            left: rc.right - pad - sz_w,
            top: top_rc.top,
            right: rc.right - pad,
            bottom: top_rc.bottom,
        };
        draw_txt(mem, top_rc, &title, c.text, DT_LEFT);
        draw_txt(mem, sz_rc, &size_str, c.muted, DT_RIGHT);
        let labels = [
            if st.copied {
                ui_text::text("record-toast-copied")
            } else {
                ui_text::text("record-toast-copy")
            },
            ui_text::text("record-toast-open"),
            ui_text::text("record-save-as"),
            ui_text::text("record-toast-pin"),
        ];
        for (i, (brc, lbl)) in st.btns.iter().zip(labels).enumerate() {
            if i == 3 && !st.animation {
                break;
            }
            let hot = st.hover == Some(i);
            let interaction = if hot {
                Interaction::Hover
            } else {
                Interaction::Idle
            };
            let style = t.style(Face::Secondary, interaction, false);
            let (bg, bd, fg) = if i == 0 && st.copied {
                let ink = Feedback::Success.ink(t);
                (aa::mix(c.panel, ink, 1, 10), ink, ink)
            } else {
                (
                    style.fill,
                    if hot { c.accent } else { style.edge },
                    style.ink,
                )
            };
            aa::rounded(mem, *brc, modal_shell::px(h, 5), bg, bd);
            draw_txt(mem, *brc, lbl, fg, DT_CENTER);
        }
        let _ = SelectObject(mem, old);
        Ok(())
    });
}

pub(super) unsafe fn update_pointer(h: HWND, lp: Option<LPARAM>) {
    if let Some(lp) = lp {
        let pt = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let dirty = ACTIVE.with_borrow_mut(|c| {
            c.as_mut().is_some_and(|s| {
                let next = s.btns.iter().position(|b| PtInRect(b, pt).as_bool());
                std::mem::replace(&mut s.hover, next) != next
            })
        });
        if dirty {
            let _ = InvalidateRect(Some(h), None, false);
        }
    } else {
        let mut pt = POINT::default();
        let over = GetCursorPos(&mut pt).is_ok()
            && ScreenToClient(h, &mut pt).as_bool()
            && ACTIVE.with_borrow(|c| {
                c.as_ref()
                    .is_some_and(|s| s.btns.iter().any(|b| PtInRect(b, pt).as_bool()))
            });
        if let Ok(cur) = LoadCursorW(None, if over { IDC_HAND } else { IDC_ARROW }) {
            SetCursor(Some(cur));
        }
    }
}
