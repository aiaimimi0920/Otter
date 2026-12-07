//! Excluded (`WDA_EXCLUDEFROMCAPTURE`) recording region frame overlay:
//! - Prepare phase: crisp `2px` `#D9FF38` right-angle border + 8 square resize handles outside `rect`.
//! - Active phase: click-through (`WS_EX_TRANSPARENT`) `2px` status border (`#EF4444` rec / `#F59E0B` paused).
use std::{cell::Cell, sync::OnceLock};
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub(super) const MSG_FRAME_RESIZED: u32 = WM_APP + 0x379;
const PAD: i32 = 8;
const MIN_SIDE: i32 = 48;
const KEY_RGB: u32 = 0x00FF00FF; // Magenta colorkey for transparent interior & exterior

pub(super) struct FrameOverlay {
    hwnd: HWND,
    raw: *mut FrameState,
}

struct FrameState {
    hud_hwnd: HWND,
    rect: Cell<RECT>,
    monitor: RECT,
    allow_resize: bool,
    recording: Cell<bool>,
    paused: Cell<bool>,
    drag: Cell<Option<(u8, POINT, RECT)>>,
}

impl FrameState {
    unsafe fn end_drag(&self, hwnd: HWND) {
        if self.drag.take().is_some() && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
}

fn bgr(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF))
}

fn outer_bounds(r: RECT) -> RECT {
    RECT {
        left: r.left - PAD,
        top: r.top - PAD,
        right: r.right + PAD,
        bottom: r.bottom + PAD,
    }
}

fn handle_rects(w: i32, h: i32) -> [RECT; 8] {
    let hs = 8;
    let l = PAD - hs;
    let r = w - PAD;
    let t = PAD - hs;
    let b = h - PAD;
    let mx = w / 2 - hs / 2;
    let my = h / 2 - hs / 2;
    let mk = |x: i32, y: i32| RECT {
        left: x,
        top: y,
        right: x + hs,
        bottom: y + hs,
    };
    [
        mk(l, t),  // 0: TL
        mk(mx, t), // 1: T
        mk(r, t),  // 2: TR
        mk(r, my), // 3: R
        mk(r, b),  // 4: BR
        mk(mx, b), // 5: B
        mk(l, b),  // 6: BL
        mk(l, my), // 7: L
    ]
}

fn hit_handle(w: i32, h: i32, pt: POINT) -> Option<u8> {
    handle_rects(w, h)
        .into_iter()
        .enumerate()
        .find_map(|(i, r)| {
            (pt.x >= r.left - 3 && pt.x <= r.right + 3 && pt.y >= r.top - 3 && pt.y <= r.bottom + 3)
                .then_some(i as u8)
        })
}

fn apply_resize(start: RECT, mon: RECT, idx: u8, dx: i32, dy: i32) -> RECT {
    // A prepared selection can be narrower than MIN_SIDE. If this handle
    // cannot reach that size on its monitor, leave the edge for the opposite handle.
    let edge = |old: i32, delta: i32, min, max| {
        if min <= max {
            old.saturating_add(delta).clamp(min, max)
        } else {
            old
        }
    };
    let mut r = start;
    if matches!(idx, 0 | 6 | 7) {
        r.left = edge(start.left, dx, mon.left, r.right.saturating_sub(MIN_SIDE));
    }
    if matches!(idx, 2 | 3 | 4) {
        r.right = edge(start.right, dx, r.left.saturating_add(MIN_SIDE), mon.right);
    }
    if matches!(idx, 0 | 1 | 2) {
        r.top = edge(start.top, dy, mon.top, r.bottom.saturating_sub(MIN_SIDE));
    }
    if matches!(idx, 4 | 5 | 6) {
        r.bottom = edge(start.bottom, dy, r.top.saturating_add(MIN_SIDE), mon.bottom);
    }
    r
}

fn ensure_class() -> Result<()> {
    static REG: OnceLock<bool> = OnceLock::new();
    if REG.get().is_some() {
        return Ok(());
    }
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(frame_proc),
            hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
            lpszClassName: w!("Otter.Record.FrameOverlay"),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let _ = REG.set(true);
    Ok(())
}

unsafe extern "system" fn frame_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(h, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const FrameState;
    if ptr.is_null() {
        return DefWindowProcW(h, msg, wp, lp);
    }
    let st = &*ptr;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR if !st.recording.get() && st.allow_resize => {
            let mut cursor = POINT::default();
            let mut wrc = RECT::default();
            if GetCursorPos(&mut cursor).is_ok() && GetWindowRect(h, &mut wrc).is_ok() {
                let local = POINT {
                    x: cursor.x - wrc.left,
                    y: cursor.y - wrc.top,
                };
                if let Some(idx) = hit_handle(wrc.right - wrc.left, wrc.bottom - wrc.top, local) {
                    let id = match idx {
                        0 | 4 => IDC_SIZENWSE,
                        2 | 6 => IDC_SIZENESW,
                        1 | 5 => IDC_SIZENS,
                        _ => IDC_SIZEWE,
                    };
                    if let Ok(c) = LoadCursorW(None, id) {
                        SetCursor(Some(c));
                        return LRESULT(1);
                    }
                }
            }
            if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
                SetCursor(Some(c));
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN if !st.recording.get() && st.allow_resize => {
            let mut wrc = RECT::default();
            if GetWindowRect(h, &mut wrc).is_err() {
                return LRESULT(0);
            }
            let local = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            if let Some(idx) = hit_handle(wrc.right - wrc.left, wrc.bottom - wrc.top, local) {
                SetCapture(h);
                if GetCapture() != h {
                    return LRESULT(0);
                }
                st.drag.set(Some((
                    idx,
                    POINT {
                        x: wrc.left + local.x,
                        y: wrc.top + local.y,
                    },
                    st.rect.get(),
                )));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if !st.recording.get() && GetCapture() == h => {
            if let Some((idx, start_pt, start_rc)) = st.drag.get() {
                let mut wrc = RECT::default();
                if GetWindowRect(h, &mut wrc).is_err() {
                    return LRESULT(0);
                }
                let cur = POINT {
                    x: wrc.left + (lp.0 as i16 as i32),
                    y: wrc.top + ((lp.0 >> 16) as i16 as i32),
                };
                let next = apply_resize(
                    start_rc,
                    st.monitor,
                    idx,
                    cur.x - start_pt.x,
                    cur.y - start_pt.y,
                );
                if next != st.rect.get() {
                    st.rect.set(next);
                    let ob = outer_bounds(next);
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        ob.left,
                        ob.top,
                        ob.right - ob.left,
                        ob.bottom - ob.top,
                        SWP_NOACTIVATE,
                    );
                    let _ = InvalidateRect(Some(h), None, false);
                    let _ = SendMessageW(st.hud_hwnd, MSG_FRAME_RESIZED, None, None);
                }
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
            let screen_dc = BeginPaint(h, &mut ps);
            let mut rc = RECT::default();
            if !screen_dc.is_invalid()
                && GetClientRect(h, &mut rc).is_ok()
                && rc.right > 0
                && rc.bottom > 0
            {
                let w = rc.right;
                let hgt = rc.bottom;
                let mem = CreateCompatibleDC(Some(screen_dc));
                let bmp = if !mem.is_invalid() {
                    CreateCompatibleBitmap(screen_dc, w, hgt)
                } else {
                    HBITMAP::default()
                };
                let (dc, old) = if !mem.is_invalid() && !bmp.is_invalid() {
                    (mem, Some(SelectObject(mem, HGDIOBJ(bmp.0))))
                } else {
                    (screen_dc, None)
                };
                let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                SetDCBrushColor(dc, bgr(KEY_RGB));
                FillRect(dc, &rc, brush);

                let color = if !st.recording.get() {
                    0xD9FF38
                } else if st.paused.get() {
                    0xF59E0B
                } else {
                    0xEF4444
                };
                SetDCBrushColor(dc, bgr(color));
                // Paint crisp 2px right-angle frame strictly outside the captured interior `[PAD..w-PAD, PAD..h-PAD]`.
                for band in [
                    RECT {
                        left: PAD - 2,
                        top: PAD - 2,
                        right: w - PAD + 2,
                        bottom: PAD,
                    },
                    RECT {
                        left: PAD - 2,
                        top: hgt - PAD,
                        right: w - PAD + 2,
                        bottom: hgt - PAD + 2,
                    },
                    RECT {
                        left: PAD - 2,
                        top: PAD,
                        right: PAD,
                        bottom: hgt - PAD,
                    },
                    RECT {
                        left: w - PAD,
                        top: PAD,
                        right: w - PAD + 2,
                        bottom: hgt - PAD,
                    },
                ] {
                    FillRect(dc, &band, brush);
                }
                if !st.recording.get() && st.allow_resize {
                    for hr in handle_rects(w, hgt) {
                        SetDCBrushColor(dc, bgr(0x12161D));
                        FillRect(dc, &hr, brush);
                        let inner = RECT {
                            left: hr.left + 1,
                            top: hr.top + 1,
                            right: hr.right - 1,
                            bottom: hr.bottom - 1,
                        };
                        SetDCBrushColor(dc, bgr(0xD9FF38));
                        FillRect(dc, &inner, brush);
                    }
                }
                if let Some(prev) = old {
                    let _ = BitBlt(screen_dc, 0, 0, w, hgt, Some(mem), 0, 0, SRCCOPY);
                    let _ = SelectObject(mem, prev);
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                }
                if !mem.is_invalid() {
                    let _ = DeleteDC(mem);
                }
            }
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

impl FrameOverlay {
    pub unsafe fn spawn(
        hud_hwnd: HWND,
        rect: RECT,
        monitor: RECT,
        allow_resize: bool,
    ) -> Result<Self> {
        ensure_class()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let ob = outer_bounds(rect);
        let raw = Box::into_raw(Box::new(FrameState {
            hud_hwnd,
            rect: Cell::new(rect),
            monitor,
            allow_resize,
            recording: Cell::new(false),
            paused: Cell::new(false),
            drag: Cell::new(None),
        }));
        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Otter.Record.FrameOverlay"),
            w!("Otter Record Frame"),
            WS_POPUP,
            ob.left,
            ob.top,
            (ob.right - ob.left).max(1),
            (ob.bottom - ob.top).max(1),
            Some(hud_hwnd),
            None,
            Some(instance),
            Some(raw.cast()),
        ) {
            Ok(h) => h,
            Err(e) => {
                drop(Box::from_raw(raw));
                return Err(e);
            }
        };
        let overlay = Self { hwnd, raw };
        let _ = SetPropW(hwnd, w!("NonRudeHWND"), Some(HANDLE(1usize as _)));
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        if GetWindowDisplayAffinity(hwnd, &mut affinity).is_err()
            || affinity != WDA_EXCLUDEFROMCAPTURE.0
        {
            return Err(Error::from(E_ACCESSDENIED));
        }
        SetLayeredWindowAttributes(hwnd, bgr(KEY_RGB), 0, LWA_COLORKEY)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(overlay)
    }

    pub fn current_rect(&self) -> RECT {
        unsafe { (*self.raw).rect.get() }
    }

    pub unsafe fn set_rect(&self, next: RECT) {
        if (*self.raw).rect.replace(next) != next {
            let ob = outer_bounds(next);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                ob.left,
                ob.top,
                (ob.right - ob.left).max(1),
                (ob.bottom - ob.top).max(1),
                SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub unsafe fn set_recording_state(&self, recording: bool, paused: bool) {
        let changed_rec = (*self.raw).recording.replace(recording) != recording;
        let changed_pause = (*self.raw).paused.replace(paused) != paused;
        if changed_rec && recording {
            (*self.raw).end_drag(self.hwnd);
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | (WS_EX_TRANSPARENT.0 as isize));
        }
        if changed_rec || changed_pause {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
}

impl Drop for FrameOverlay {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}

#[cfg(test)]
#[path = "record_frame_overlay_tests.rs"]
mod tests;
