//! Frame-header painting (Pin-strip dark palette `#090C11` + `#D9FF38`), preset popup and drag input routing.
use super::*;
use windows::Win32::UI::{
    Controls::WM_MOUSELEAVE,
    Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
};

const BG_PILL: u32 = 0x090C11;
const BORDER_IDLE: u32 = 0x292C31;
const SIGNAL_LIME: u32 = 0xD9FF38;
const TEXT_WARM: u32 = 0xF7F8EF;
const MUTED_GRIP: u32 = 0x929A9F;

unsafe fn show_preset_menu(h: HWND, identity: *const HeaderState, frame: HWND) {
    let presets = [
        (1usize, "record-preset-free", FramePreset::Free),
        (2, "record-preset-1080p", FramePreset::FullHd1080),
        (3, "record-preset-720p", FramePreset::Hd720),
        (4, "record-preset-16-9", FramePreset::Ratio16x9),
        (5, "record-preset-1-1", FramePreset::Ratio1x1),
    ];
    let items: Vec<crate::native_menu::Item> = presets
        .iter()
        .map(|&(command, key, _)| crate::native_menu::Item {
            command,
            label: ui_text::text(key).to_owned(),
            enabled: true,
            checked: false,
            radio: false,
            default: false,
            separator: false,
            children: None,
            delete: None,
            preview: None,
            thumbnail: None,
        })
        .collect();
    let mut rc = RECT::default();
    let _ = GetWindowRect(h, &mut rc);
    let Ok(Some(chosen)) = crate::native_menu::cascade::track_live(
        h,
        items,
        POINT {
            x: rc.left,
            y: rc.bottom + 2,
        },
        |_| Ok(()),
    ) else {
        return;
    };
    if GetWindowLongPtrW(h, GWLP_USERDATA) != identity as isize || !IsWindow(Some(frame)).as_bool()
    {
        return;
    }
    if let Some((_, _, preset)) = presets.iter().find(|p| p.0 == chosen) {
        let _ = SendMessageW(
            frame,
            MSG_HEADER_PRESET,
            Some(WPARAM(*preset as usize)),
            None,
        );
    }
}

unsafe fn paint(h: HWND, dc: HDC, st: &HeaderState) {
    let mut rc = RECT::default();
    if GetClientRect(h, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        let hot = st.hot.get();
        let border = if hot { SIGNAL_LIME } else { BORDER_IDLE };
        let mk = |l, t, r, b| RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        };
        modal_shell::aa::rounded(mem, rc, modal_shell::px(h, 6), BG_PILL, border);
        let (cy, dot, step, gx) = (
            (rc.top + rc.bottom) / 2,
            modal_shell::px(h, 2).max(2),
            modal_shell::px(h, 4).max(3),
            modal_shell::px(h, 10),
        );
        for row in -1..=1 {
            for col in 0..=1 {
                let (x, y) = (gx + col * step, cy + row * step - dot / 2);
                modal_shell::aa::fill(mem, mk(x, y, x + dot, y + dot), MUTED_GRIP);
            }
        }
        let drop_w = modal_shell::px(h, 24);
        let div_x = (rc.right - drop_w).max(gx + step * 2);
        let vpad = modal_shell::px(h, 5);
        let div_bot = (rc.bottom - vpad).max(rc.top + vpad + 1);
        modal_shell::aa::fill(
            mem,
            mk(div_x, rc.top + vpad, div_x + 1, div_bot),
            BORDER_IDLE,
        );
        let chev_x = div_x + drop_w / 2;
        let chev_rgb = if hot { SIGNAL_LIME } else { MUTED_GRIP };
        let ch_half = modal_shell::px(h, 3).max(2);
        for row in 0..=ch_half {
            let (span, y) = (ch_half - row, cy - ch_half / 2 + row);
            modal_shell::aa::fill(
                mem,
                mk(chev_x - span, y, chev_x + span + 1, y + 1),
                chev_rgb,
            );
        }
        let r = st.rect.get();
        let label = format!(
            "{} × {}",
            (r.right - r.left).max(0),
            (r.bottom - r.top).max(0)
        );
        let mut wide: Vec<u16> = label.encode_utf16().collect();
        let font = super::header_font(h);
        let old = if !font.is_invalid() {
            SelectObject(mem, HGDIOBJ(font.0))
        } else {
            SelectObject(mem, GetStockObject(DEFAULT_GUI_FONT))
        };
        let _ = SetBkMode(mem, TRANSPARENT);
        let _ = SetTextColor(mem, modal_shell::bgr(TEXT_WARM));
        let mut trc = RECT {
            left: gx + step * 2 + modal_shell::px(h, 4),
            right: div_x - modal_shell::px(h, 4),
            ..rc
        };
        DrawTextW(
            mem,
            &mut wide,
            &mut trc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = SelectObject(mem, old);
        if !font.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
        Ok(())
    });
}

pub(super) unsafe extern "system" fn header_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(h, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const HeaderState;
    if ptr.is_null() {
        return DefWindowProcW(h, msg, wp, lp);
    }
    let st = &*ptr;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            let (mut pt, mut rc) = (POINT::default(), RECT::default());
            let in_drop = GetCursorPos(&mut pt).is_ok()
                && ScreenToClient(h, &mut pt).as_bool()
                && GetClientRect(h, &mut rc).is_ok()
                && pt.x >= rc.right - modal_shell::px(h, 24);
            if let Ok(c) = LoadCursorW(None, if in_drop { IDC_HAND } else { IDC_SIZEALL }) {
                SetCursor(Some(c));
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE if GetCapture() != h => {
            if !st.hot.replace(true) {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    ..Default::default()
                });
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if st.hot.replace(false) {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mut rc = RECT::default();
            if GetClientRect(h, &mut rc).is_ok()
                && (lp.0 as i16 as i32) >= rc.right - modal_shell::px(h, 24)
            {
                show_preset_menu(h, ptr, st.frame_hwnd);
                return LRESULT(0);
            }
            let mut sp = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let _ = ClientToScreen(h, &mut sp);
            SetCapture(h);
            if GetCapture() == h {
                st.drag.set(Some(sp));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == h => {
            if let Some(prev) = st.drag.get() {
                let mut sp = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                let _ = ClientToScreen(h, &mut sp);
                let (dx, dy) = (sp.x - prev.x, sp.y - prev.y);
                if dx != 0 || dy != 0 {
                    st.drag.set(Some(sp));
                    let _ = SendMessageW(
                        st.frame_hwnd,
                        MSG_HEADER_PAN,
                        Some(WPARAM(dx as isize as usize)),
                        Some(LPARAM(dy as isize)),
                    );
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CANCELMODE => {
            if st.drag.take().is_some() && GetCapture() == h {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            st.drag.set(None);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if !dc.is_invalid() {
                paint(h, dc, st);
            }
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
