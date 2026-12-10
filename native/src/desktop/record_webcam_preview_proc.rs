//! Excluded webcam preview layout, gesture routing, and layered presentation.
use super::*;

pub(super) unsafe fn paint_bubble(hwnd: HWND, st: &PreviewState, pos: Option<POINT>) -> Result<()> {
    let side = st.win_pad.get().0.max(8);
    let (seq, frame) = st.flags.webcam_frame.latest();
    let mic_on = st.flags.effective_audio_sources().microphone;
    let vu = if mic_on { st.flags.live_mix.vu() } else { 0 };
    let vu = vu.clamp(180, 480) - 180;
    let len = side as usize * side as usize * 4;
    let _lease = crate::pixels::reserve(len).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
    let mut pbgra = zeroize::Zeroizing::new(vec![0u8; len]);
    let src = frame.as_ref().map(|f| (f.bgra(), f.side()));
    render_preview_pbgra(
        &mut pbgra,
        side as u32,
        dpi_of(hwnd),
        src,
        style_of(&st.flags),
        vu + 180,
    );
    let u = side as u32;
    let mut bitmap = st.bitmap.take();
    if bitmap.as_ref().is_none_or(|b| b.size.width != u) {
        bitmap = Some(Bitmap::new(D2D_SIZE_U {
            width: u,
            height: u,
        })?);
    }
    let bmp = bitmap.as_ref().unwrap();
    let mut bmi = BITMAPINFO::default();
    let h = &mut bmi.bmiHeader;
    (
        h.biSize,
        h.biWidth,
        h.biHeight,
        h.biPlanes,
        h.biBitCount,
        h.biCompression,
    ) = (
        size_of::<BITMAPINFOHEADER>() as u32,
        side,
        -side,
        1,
        32,
        BI_RGB.0,
    );
    let ptr = pbgra.as_ptr().cast();
    if SetDIBitsToDevice(bmp.dc(), 0, 0, u, u, 0, 0, 0, u, ptr, &bmi, DIB_RGB_COLORS) == 0 {
        return Err(Error::from_win32());
    }
    GdiFlush().ok()?;
    let sz = SIZE { cx: side, cy: side };
    let (pt0, op, a) = (POINT::default(), AC_SRC_OVER as u8, AC_SRC_ALPHA as u8);
    let blend = BLENDFUNCTION {
        BlendOp: op,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: a,
    };
    let dc = Some(bmp.dc());
    let z = COLORREF(0);
    let result = UpdateLayeredWindow(
        hwnd,
        None,
        pos.as_ref().map(std::ptr::from_ref),
        Some(&sz),
        dc,
        Some(&pt0),
        z,
        Some(&blend),
        ULW_ALPHA,
    );
    st.bitmap.replace(bitmap);
    if result.is_ok() {
        st.last_paint.set((seq, vu));
    }
    result
}

pub(super) unsafe fn reposition(hwnd: HWND, st: &PreviewState, repaint: bool) {
    let (side, pad, pos) = compute_layout(hwnd, st.region.get(), style_of(&st.flags));
    let resized = st.win_pad.replace((side, pad)).0 != side;
    if repaint || resized {
        let _ = paint_bubble(hwnd, st, Some(pos));
    } else {
        let fl = SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), pos.x, pos.y, 0, 0, fl);
    }
}

unsafe fn end_drag(h: HWND, st: &PreviewState, snap: bool, release: bool) {
    if st.drag.take().is_none() {
        return;
    }
    if release && GetCapture() == h {
        let _ = ReleaseCapture();
    }
    let mut rc = RECT::default();
    if snap && GetWindowRect(h, &mut rc).is_ok() {
        let mid = POINT {
            x: (rc.left + rc.right) / 2,
            y: (rc.top + rc.bottom) / 2,
        };
        if let Ok(mut style) = st.flags.pip_style.lock() {
            style.corner = snap_corner_for_point(st.region.get(), mid);
        }
    }
    reposition(h, st, true);
}

pub(super) unsafe extern "system" fn preview_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let ptr = (*(lp.0 as *const CREATESTRUCTW)).lpCreateParams as isize;
        SetWindowLongPtrW(h, GWLP_USERDATA, ptr);
    }
    let Some(st) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const PreviewState).as_ref() else {
        return DefWindowProcW(h, msg, wp, lp);
    };
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let (mut pt, mut rc) = (POINT::default(), RECT::default());
            if GetCursorPos(&mut pt).is_ok() && GetWindowRect(h, &mut rc).is_ok() {
                SetCapture(h);
                if GetCapture() == h {
                    st.drag.set(Some((
                        pt,
                        POINT {
                            x: rc.left,
                            y: rc.top,
                        },
                    )));
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == h => {
            let mut cur = POINT::default();
            if let (Some((p0, o0)), Ok(())) = (st.drag.get(), GetCursorPos(&mut cur)) {
                let (reg, (side, pad)) = (st.region.get(), st.win_pad.get());
                let mx = (reg.right - side + pad).max(reg.left - pad);
                let my = (reg.bottom - side + pad).max(reg.top - pad);
                let nx = (o0.x + cur.x - p0.x).clamp(reg.left - pad, mx);
                let ny = (o0.y + cur.y - p0.y).clamp(reg.top - pad, my);
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOPMOST),
                    nx,
                    ny,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED => {
            end_drag(h, st, msg == WM_LBUTTONUP, msg != WM_CAPTURECHANGED);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Ok(mut style) = st.flags.pip_style.lock() {
                style.size = style.size.step(((wp.0 >> 16) as i16) as i32);
            }
            reposition(h, st, true);
            LRESULT(0)
        }
        WM_CONTEXTMENU => {
            let _ = PostMessageW(Some(st.hud_hwnd), MSG_WEBCAM_MENU, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_DPICHANGED if st.drag.get().is_none() && IsWindowVisible(h).as_bool() => {
            reposition(h, st, true);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TICK_ID && st.drag.get().is_none() => {
            let vu = if st.flags.effective_audio_sources().microphone {
                st.flags.live_mix.vu().clamp(180, 480) - 180
            } else {
                0
            };
            if (st.flags.webcam_frame.seq(), vu) != st.last_paint.get() {
                let _ = paint_bubble(h, st, None);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
