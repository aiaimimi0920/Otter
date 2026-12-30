//! Shared 4-edge snap (`<= 16px`), `420ms` auto-collapse geometry (`EdgeSnapState`),
//! `neuro_mini_ui` drag subclass, and `#D9FF38` collapsed edge tab window for `OverlayStrip`.
use std::{cell::Cell, sync::OnceLock};
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
            Shell::{DefSubclassProc, RemoveWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

pub(in crate::desktop) const COLLAPSE_DELAY_MS: u64 = 420;
pub(in crate::desktop) const EDGE_SNAP_DIP: i32 = 16;
pub(in crate::desktop) const DRAG_SUBCLASS: usize = 0x4F53_5452;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum DockEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::desktop) struct EdgeSnapState {
    pub origin: POINT,
    pub edge: Option<DockEdge>,
    pub collapsed: bool,
    pub leave_since: Option<u64>,
}

impl Default for EdgeSnapState {
    fn default() -> Self {
        Self {
            origin: POINT { x: 0, y: 0 },
            edge: Some(DockEdge::Top),
            collapsed: false,
            leave_since: None,
        }
    }
}

impl EdgeSnapState {
    /// An owner-following bar stays at its work-area placement. Only the
    /// collapsed tab is pinned to the physical monitor edge.
    pub fn track_anchored(&mut self, monitor: RECT, bounds: RECT, snap_px: i32) {
        self.snap_in_bounds(
            monitor,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            snap_px,
        );
        self.origin = POINT {
            x: bounds.left,
            y: bounds.top,
        };
    }

    pub fn snap_in_bounds(
        &mut self,
        monitor: RECT,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        snap_px: i32,
    ) -> POINT {
        let mut nx = x.clamp(monitor.left, (monitor.right - w).max(monitor.left));
        let mut ny = y.clamp(monitor.top, (monitor.bottom - h).max(monitor.top));
        self.edge = if ny <= monitor.top + snap_px {
            ny = monitor.top;
            Some(DockEdge::Top)
        } else if ny + h >= monitor.bottom - snap_px {
            ny = (monitor.bottom - h).max(monitor.top);
            Some(DockEdge::Bottom)
        } else if nx <= monitor.left + snap_px {
            nx = monitor.left;
            Some(DockEdge::Left)
        } else if nx + w >= monitor.right - snap_px {
            nx = (monitor.right - w).max(monitor.left);
            Some(DockEdge::Right)
        } else {
            None
        };
        self.origin = POINT { x: nx, y: ny };
        self.origin
    }

    pub fn collapsed_rect(&self, monitor: RECT, bar_w: i32, bar_h: i32, scale: f32) -> RECT {
        let thick = (10.0 * scale).round().max(8.0) as i32;
        let long = (92.0 * scale).round().max(64.0) as i32;
        match self.edge.unwrap_or(DockEdge::Top) {
            DockEdge::Top => {
                let cx = (self.origin.x + bar_w / 2).clamp(
                    monitor.left + long / 2,
                    (monitor.right - long / 2).max(monitor.left + long / 2),
                );
                RECT {
                    left: cx - long / 2,
                    top: monitor.top,
                    right: cx + long / 2,
                    bottom: monitor.top + thick,
                }
            }
            DockEdge::Bottom => {
                let cx = (self.origin.x + bar_w / 2).clamp(
                    monitor.left + long / 2,
                    (monitor.right - long / 2).max(monitor.left + long / 2),
                );
                RECT {
                    left: cx - long / 2,
                    top: monitor.bottom - thick,
                    right: cx + long / 2,
                    bottom: monitor.bottom,
                }
            }
            DockEdge::Left => {
                let cy = (self.origin.y + bar_h / 2).clamp(
                    monitor.top + long / 2,
                    (monitor.bottom - long / 2).max(monitor.top + long / 2),
                );
                RECT {
                    left: monitor.left,
                    top: cy - long / 2,
                    right: monitor.left + thick,
                    bottom: cy + long / 2,
                }
            }
            DockEdge::Right => {
                let cy = (self.origin.y + bar_h / 2).clamp(
                    monitor.top + long / 2,
                    (monitor.bottom - long / 2).max(monitor.top + long / 2),
                );
                RECT {
                    left: monitor.right - thick,
                    top: cy - long / 2,
                    right: monitor.right,
                    bottom: cy + long / 2,
                }
            }
        }
    }

    pub fn mark_leave(&mut self, now_ms: u64) {
        if self.edge.is_some() && !self.collapsed && self.leave_since.is_none() {
            self.leave_since = Some(now_ms);
        }
    }

    pub fn clear_leave(&mut self) {
        self.leave_since = None;
    }

    pub fn tick_collapse(&mut self, now_ms: u64) -> bool {
        if let Some(since) = self.leave_since {
            if self.edge.is_some()
                && !self.collapsed
                && now_ms.saturating_sub(since) >= COLLAPSE_DELAY_MS
            {
                self.collapsed = true;
                self.leave_since = None;
                return true;
            }
        }
        false
    }
}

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
                    let dpi = GetDpiForWindow(panel).max(96) as i32;
                    let snap_px = (EDGE_SNAP_DIP * dpi + 48) / 96;
                    let mut sn = st.snap.get();
                    let pt = sn.snap_in_bounds(
                        st.monitor.get(),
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
