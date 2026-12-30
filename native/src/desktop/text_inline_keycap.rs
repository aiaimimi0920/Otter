//! An optional, capture-excluded keyboard cue owned by the inline popup, never by the image.
use super::*;

pub(super) unsafe fn create(popup: HWND) -> Result<desktop::Window> {
    let class = w!("Otter.Native.Annotation.Keycap");
    if RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(procedure),
        lpszClassName: class,
        ..Default::default()
    }) == 0
        && GetLastError() != ERROR_CLASS_ALREADY_EXISTS
    {
        return Err(Error::from_win32());
    }
    let cap = desktop::Window(CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED,
        class,
        w!(""),
        WS_POPUP,
        0,
        0,
        1,
        1,
        Some(popup),
        None,
        None,
        None,
    )?);
    SetWindowDisplayAffinity(cap.0, WDA_EXCLUDEFROMCAPTURE)?;
    SetLayeredWindowAttributes(cap.0, COLORREF(0), 245, LWA_ALPHA)?;
    Ok(cap)
}

fn bounds(pin: RECT, edit: RECT, dpi: u32) -> Option<RECT> {
    let px = |n: i32| (n * dpi.clamp(96, 768) as i32 + 48) / 96;
    let (w, h) = (px(56), px(17));
    if pin.right - pin.left < w || edit.right <= pin.left || edit.left >= pin.right {
        return None;
    }
    let left = (edit.right - w).clamp(pin.left, pin.right - w);
    let top = if edit.bottom >= pin.top && edit.bottom + h <= pin.bottom {
        edit.bottom
    } else if edit.top <= pin.bottom && edit.top - h >= pin.top {
        edit.top - h
    } else {
        return None;
    };
    Some(RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    })
}

pub(super) unsafe fn place(popup: HWND, cap: HWND) -> Result<()> {
    if !IsWindowVisible(popup).as_bool() {
        return Ok(());
    }
    let mut pin = RECT::default();
    let mut edit = RECT::default();
    GetWindowRect(GetWindow(popup, GW_OWNER)?, &mut pin)?;
    GetWindowRect(popup, &mut edit)?;
    let work = desktop::tool_panel::position::work_area(&edit)?;
    pin.left = pin.left.max(work.left);
    pin.top = pin.top.max(work.top);
    pin.right = pin.right.min(work.right);
    pin.bottom = pin.bottom.min(work.bottom);
    let Some(r) = bounds(pin, edit, GetDpiForWindow(popup)) else {
        let _ = ShowWindow(cap, SW_HIDE);
        return Ok(());
    };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut old = RECT::default();
    GetWindowRect(cap, &mut old)?;
    if old == r && IsWindowVisible(cap).as_bool() {
        return Ok(());
    }
    if old.right - old.left != w || old.bottom - old.top != h {
        paint::rounded(cap, w, h, h / 3)?;
    }
    SetWindowPos(
        cap,
        None,
        r.left,
        r.top,
        w,
        h,
        SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
    )
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let mut rect = RECT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if GetClientRect(hwnd, &mut rect).is_ok() {
                SetDCBrushColor(dc, COLORREF(0x1b1818));
                FillRect(dc, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
                SetTextColor(dc, COLORREF(0x38ffd9));
                SetBkMode(dc, TRANSPARENT);
                let font = CreateFontW(
                    -rect.bottom * 3 / 4,
                    0,
                    0,
                    0,
                    FW_MEDIUM.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH.0 as u32,
                    w!("Segoe UI"),
                );
                let old = SelectObject(dc, font.into());
                let mut label: Vec<u16> = "↵ · Esc".encode_utf16().collect();
                DrawTextW(
                    dc,
                    &mut label,
                    &mut rect,
                    DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
                );
                SelectObject(dc, old);
                let _ = DeleteObject(font.into());
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
#[test]
fn cue_flips_above_or_disappears_without_covering_text() {
    let pin = RECT {
        left: -200,
        top: 0,
        right: 0,
        bottom: 100,
    };
    let mut edit = RECT {
        left: -190,
        top: 10,
        right: -155,
        bottom: 40,
    };
    let below = bounds(pin, edit, 144).unwrap();
    assert_eq!((below.left, below.top, below.bottom), (-200, 40, 66));
    edit.top = 60;
    edit.bottom = 90;
    assert_eq!(bounds(pin, edit, 144).unwrap().bottom, 60);
    edit.top = 20;
    assert_eq!(bounds(pin, edit, 144), None);
    assert_eq!(bounds(RECT { left: -50, ..pin }, edit, 96), None);
}
