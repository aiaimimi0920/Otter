//! Native drag capture, edge tab painting and HWND lifetime for OverlayStrip.
use super::tool_panel::strip::position::toolbar_bounds;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_interaction::toolbar_placement::snap_distance;
pub(in crate::desktop) use otter_interaction::toolbar_placement::EdgeSnapState;
use std::{cell::Cell, sync::OnceLock};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, FillRect, GetStockObject, RoundRect, SelectObject,
    SetDCBrushColor, DC_BRUSH, HBRUSH, NULL_PEN, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};

pub(in crate::desktop) const DRAG_SUBCLASS: usize = 0x4F53_5452;

pub(in crate::desktop) struct DragState {
    pub dragging: Cell<Option<POINT>>,
    pub moved: Cell<bool>,
    pub monitor: Cell<RECT>,
    pub snap: Cell<EdgeSnapState>,
}

pub(in crate::desktop) unsafe fn create_edge_tab(owner: HWND) -> Result<HWND> {
    static REG: OnceLock<bool> = OnceLock::new();
    if REG.get().is_none() {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tab_proc),
            hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
            lpszClassName: w!("Otter.OverlayStrip.EdgeTab"),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let _ = REG.set(true);
    }
    let h = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("Otter.OverlayStrip.EdgeTab"),
        w!(""),
        WS_POPUP,
        0,
        0,
        80,
        10,
        Some(owner),
        None,
        Some(HINSTANCE(GetModuleHandleW(None)?.0)),
        None,
    )?;
    let _ = SetPropW(h, w!("NonRudeHWND"), Some(HANDLE(1usize as _)));
    if let Err(e) = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) {
        let _ = DestroyWindow(h);
        return Err(e);
    }
    let mut affinity = 0;
    if let Err(e) = GetWindowDisplayAffinity(h, &mut affinity) {
        let _ = DestroyWindow(h);
        return Err(e);
    }
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        let _ = DestroyWindow(h);
        return Err(Error::from(E_ACCESSDENIED));
    }
    Ok(h)
}

unsafe extern "system" fn tab_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let mut rc = RECT::default();
            if !dc.is_invalid() && GetClientRect(h, &mut rc).is_ok() {
                let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                SetDCBrushColor(dc, COLORREF(0x001D1612));
                FillRect(dc, &rc, brush);
                let inset = RECT {
                    left: rc.left + 2,
                    top: rc.top + 2,
                    right: (rc.right - 2).max(rc.left + 3),
                    bottom: (rc.bottom - 2).max(rc.top + 3),
                };
                SetDCBrushColor(dc, COLORREF(0x0038FFD9));
                let old = SelectObject(dc, brush.into());
                let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
                let thickness = rc.right.min(rc.bottom);
                let _ = RoundRect(
                    dc,
                    inset.left,
                    inset.top,
                    inset.right,
                    inset.bottom,
                    thickness,
                    thickness,
                );
                SelectObject(dc, old_pen);
                SelectObject(dc, old);
                // The chevron points inward regardless of the docked edge.
                SetDCBrushColor(dc, COLORREF(0x001D1612));
                let sign = if GetWindowLongPtrW(h, GWLP_USERDATA) == 0 {
                    1
                } else {
                    -1
                };
                let radius = (thickness / 3).max(2);
                for i in -radius..=radius {
                    let j = sign * (radius / 2 - i.abs());
                    let (dx, dy) = if rc.right > rc.bottom { (i, j) } else { (j, i) };
                    let (x, y) = (rc.right / 2 + dx, rc.bottom / 2 + dy);
                    FillRect(
                        dc,
                        &RECT {
                            left: x - 1,
                            top: y - 1,
                            right: x + 1,
                            bottom: y + 1,
                        },
                        brush,
                    );
                }
            }
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

pub(in crate::desktop) unsafe extern "system" fn drag_subclass(
    panel: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(panel, Some(drag_subclass), id);
        return DefSubclassProc(panel, msg, wp, lp);
    }
    let st = &*(data as *const DragState);
    match msg {
        WM_LBUTTONDOWN => {
            let mut sp = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let _ = ClientToScreen(panel, &mut sp);
            let mut cur = RECT::default();
            if GetWindowRect(panel, &mut cur).is_ok() {
                SetCapture(panel);
                if GetCapture() == panel {
                    st.dragging.set(Some(POINT {
                        x: sp.x - cur.left,
                        y: sp.y - cur.top,
                    }));
                }
                return LRESULT(0);
            }
        }
        WM_MOUSEMOVE => {
            if let Some(off) = st.dragging.get() {
                let mut sp = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                let _ = ClientToScreen(panel, &mut sp);
                let mut cur = RECT::default();
                if GetWindowRect(panel, &mut cur).is_ok() {
                    let (w, h) = (cur.right - cur.left, cur.bottom - cur.top);
                    let snap_px = snap_distance(GetDpiForWindow(panel));
                    let mut sn = st.snap.get();
                    let pt = sn.snap_in_bounds(
                        toolbar_bounds(st.monitor.get()),
                        sp.x - off.x,
                        sp.y - off.y,
                        w,
                        h,
                        snap_px,
                    );
                    st.snap.set(sn);
                    st.moved.set(true);
                    let _ = SetWindowPos(
                        panel,
                        None,
                        pt.x,
                        pt.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    let _ = neuro_mini_ui::sync_attached(panel);
                    return LRESULT(0);
                }
            }
        }
        WM_LBUTTONUP => {
            if st.dragging.take().is_some() {
                if GetCapture() == panel {
                    let _ = ReleaseCapture();
                }
                return LRESULT(0);
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => st.dragging.set(None),
        _ => {}
    }
    DefSubclassProc(panel, msg, wp, lp)
}
