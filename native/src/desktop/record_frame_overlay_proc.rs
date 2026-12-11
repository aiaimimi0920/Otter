//! Frame overlay painting, hit testing, mouse capture and resize dispatch.
use super::*;

unsafe fn fill_rect_box(dc: HDC, brush: HBRUSH, left: i32, top: i32, right: i32, bottom: i32) {
    let r = RECT {
        left,
        top,
        right,
        bottom,
    };
    FillRect(dc, &r, brush);
}

unsafe fn draw_follow_guide(h: HWND, dc: HDC, brush: HBRUSH, w: i32, hgt: i32, pad: i32) {
    let (iw, ih) = (w - pad * 2, hgt - pad * 2);
    if iw < 40 || ih < 40 {
        return;
    }
    let m = (1.0 - otter_core::record_follow_cursor::DEADZONE_RATIO) * 0.5;
    let (l, t) = (
        pad + (iw as f32 * m).round() as i32,
        pad + (ih as f32 * m).round() as i32,
    );
    let (r, b) = (
        w - pad - (iw as f32 * m).round() as i32,
        hgt - pad - (ih as f32 * m).round() as i32,
    );
    let (dash, gap) = (modal_shell::px(h, 6).max(4), modal_shell::px(h, 5).max(3));
    SetDCBrushColor(dc, modal_shell::bgr(0x6E7A8D));
    let mut x = l;
    while x < r {
        let xr = (x + dash).min(r);
        fill_rect_box(dc, brush, x, t, xr, t + 1);
        fill_rect_box(dc, brush, x, b - 1, xr, b);
        x += dash + gap;
    }
    let mut y = t;
    while y < b {
        let yb = (y + dash).min(b);
        fill_rect_box(dc, brush, l, y, l + 1, yb);
        fill_rect_box(dc, brush, r - 1, y, r, yb);
        y += dash + gap;
    }
    let (cx, cy, arm) = (w / 2, hgt / 2, modal_shell::px(h, 6).max(4));
    fill_rect_box(dc, brush, cx - arm, cy, cx + arm + 1, cy + 1);
    fill_rect_box(dc, brush, cx, cy - arm, cx + 1, cy + arm + 1);
}

unsafe fn paint_frame(h: HWND, screen_dc: HDC, st: &FrameState) {
    let mut rc = RECT::default();
    if screen_dc.is_invalid()
        || GetClientRect(h, &mut rc).is_err()
        || rc.right <= 0
        || rc.bottom <= 0
    {
        return;
    }
    let ((w, hgt), (pad, hs, _)) = ((rc.right, rc.bottom), metrics(h));
    let _ = neuro_mini_ui::paint_batch::control(screen_dc, rc, |dc| {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(dc, modal_shell::bgr(KEY_RGB));
        FillRect(dc, &rc, brush);
        let color = if !st.recording.get() {
            0xD9FF38
        } else if st.paused.get() {
            0xF59E0B
        } else {
            0xFF4D5E
        };
        let bw = modal_shell::px(h, 2).max(2);
        SetDCBrushColor(dc, modal_shell::bgr(color));
        for (l, t, r, b) in [
            (pad - bw, pad - bw, w - pad + bw, pad),
            (pad - bw, hgt - pad, w - pad + bw, hgt - pad + bw),
            (pad - bw, pad, pad, hgt - pad),
            (w - pad, pad, w - pad + bw, hgt - pad),
        ] {
            fill_rect_box(dc, brush, l, t, r, b);
        }
        if !st.recording.get() && st.allow_resize {
            let thick = modal_shell::px(h, 3).max(3);
            let arm = modal_shell::px(h, 16)
                .min((w - pad * 2) / 3)
                .min((hgt - pad * 2) / 3)
                .max(6);
            for (hx, vx) in [(pad - thick, pad - thick), (w - pad - arm, w - pad)] {
                for (hy, vy) in [(pad - thick, pad - thick), (hgt - pad, hgt - pad - arm)] {
                    fill_rect_box(dc, brush, hx, hy, hx + arm + thick, hy + thick);
                    fill_rect_box(dc, brush, vx, vy, vx + thick, vy + arm + thick);
                }
            }
            for hr in presets::handle_rects(w, hgt, pad, hs) {
                let r = from_b(hr);
                SetDCBrushColor(dc, modal_shell::bgr(0x090C11));
                FillRect(dc, &r, brush);
                SetDCBrushColor(dc, modal_shell::bgr(0xD9FF38));
                FillRect(dc, &modal_shell::aa::inset(r, 1), brush);
            }
            if st.follow_guide.get() {
                draw_follow_guide(h, dc, brush, w, hgt, pad);
            }
        }
        Ok(())
    });
}

pub(super) unsafe extern "system" fn frame_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        SetWindowLongPtrW(
            h,
            GWLP_USERDATA,
            (*(lp.0 as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    let Some(st) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const FrameState).as_ref() else {
        return DefWindowProcW(h, msg, wp, lp);
    };
    let active_edit = !st.recording.get() && st.allow_resize;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        header::MSG_HEADER_PAN if active_edit => {
            let pan = presets::apply_pan(
                to_b(st.rect.get()),
                to_b(st.monitor),
                wp.0 as isize as i32,
                lp.0 as i32,
            );
            apply_new_rect(h, st, from_b(pan), true);
            LRESULT(0)
        }
        header::MSG_HEADER_PRESET if active_edit => {
            let preset = match wp.0 {
                1 => FramePreset::FullHd1080,
                2 => FramePreset::Hd720,
                3 => FramePreset::Ratio16x9,
                4 => FramePreset::Ratio1x1,
                _ => FramePreset::Free,
            };
            st.preset.set(preset);
            let next = presets::apply_preset(to_b(st.rect.get()), to_b(st.monitor), preset);
            apply_new_rect(h, st, from_b(next), true);
            LRESULT(0)
        }
        WM_SETCURSOR if active_edit => {
            let (mut cursor, mut wrc) = (POINT::default(), RECT::default());
            let (pad, hs, hot) = metrics(h);
            let id = if GetCursorPos(&mut cursor).is_ok() && GetWindowRect(h, &mut wrc).is_ok() {
                match presets::hit_test(
                    wrc.right - wrc.left,
                    wrc.bottom - wrc.top,
                    pad,
                    hs,
                    hot,
                    cursor.x - wrc.left,
                    cursor.y - wrc.top,
                ) {
                    Some(HitZone::Handle(0 | 4)) => IDC_SIZENWSE,
                    Some(HitZone::Handle(2 | 6)) => IDC_SIZENESW,
                    Some(HitZone::Handle(1 | 5)) => IDC_SIZENS,
                    Some(HitZone::Handle(_)) => IDC_SIZEWE,
                    Some(HitZone::Move) => IDC_SIZEALL,
                    None => IDC_ARROW,
                }
            } else {
                IDC_ARROW
            };
            if let Ok(c) = LoadCursorW(None, id) {
                SetCursor(Some(c));
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN if active_edit => {
            let mut wrc = RECT::default();
            if GetWindowRect(h, &mut wrc).is_ok() {
                let ((lx, ly), (pad, hs, hot)) = (pt_from_lp(lp), metrics(h));
                if let Some(zone) = presets::hit_test(
                    wrc.right - wrc.left,
                    wrc.bottom - wrc.top,
                    pad,
                    hs,
                    hot,
                    lx,
                    ly,
                ) {
                    SetCapture(h);
                    if GetCapture() == h {
                        st.drag.set(Some((
                            zone,
                            POINT {
                                x: wrc.left + lx,
                                y: wrc.top + ly,
                            },
                            st.rect.get(),
                        )));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if !st.recording.get() && GetCapture() == h => {
            let mut wrc = RECT::default();
            if let (Some((zone, start_pt, start_rc)), Ok(())) =
                (st.drag.get(), GetWindowRect(h, &mut wrc))
            {
                let (lx, ly) = pt_from_lp(lp);
                let (dx, dy) = (wrc.left + lx - start_pt.x, wrc.top + ly - start_pt.y);
                let next = match zone {
                    HitZone::Handle(idx) => {
                        apply_resize_preset(start_rc, st.monitor, idx, dx, dy, st.preset.get())
                    }
                    HitZone::Move => {
                        from_b(presets::apply_pan(to_b(start_rc), to_b(st.monitor), dx, dy))
                    }
                };
                apply_new_rect(h, st, next, true);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CANCELMODE => {
            st.end_drag(h);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            st.drag.set(None);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            paint_frame(h, BeginPaint(h, &mut ps), st);
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
