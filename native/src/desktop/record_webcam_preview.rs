//! Excluded (`WDA_EXCLUDEFROMCAPTURE`) layered desktop webcam self-monitor bubble.
//! Supports Prepare/Active 4-corner drag-and-snap, scroll wheel S/M/L sizing,
//! and right-click context menu dispatch without capturing itself into frames.
use super::*;
use crate::software_dib::Bitmap;
use otter_core::record_webcam_pip::{
    pip_diameter, pip_rect_on_canvas, render_preview_pbgra, PipCorner, PipStyle,
};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    sync::OnceLock,
};
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

pub(super) const MSG_WEBCAM_MENU: u32 = WM_APP + 0x377;
const TICK_ID: usize = 0x5743;
const CLS: PCWSTR = w!("Otter.Record.WebcamPreview");

pub(in crate::desktop::record_entry) struct WebcamPreview {
    hwnd: HWND,
    raw: *mut PreviewState,
}

struct PreviewState {
    hud_hwnd: HWND,
    flags: Arc<Controls>,
    region: Cell<RECT>,
    win_pad: Cell<(i32, i32)>,
    last_paint: Cell<(u64, u16)>,
    bitmap: RefCell<Option<Bitmap>>,
    drag: Cell<Option<(POINT, POINT)>>,
}

fn style_of(flags: &Controls) -> PipStyle {
    flags.pip_style.lock().map(|s| *s).unwrap_or_default()
}

pub(in crate::desktop::record_entry) fn snap_corner_for_point(r: RECT, pt: POINT) -> PipCorner {
    match (pt.x < (r.left + r.right) / 2, pt.y < (r.top + r.bottom) / 2) {
        (true, true) => PipCorner::TopLeft,
        (false, true) => PipCorner::TopRight,
        (true, false) => PipCorner::BottomLeft,
        (false, false) => PipCorner::BottomRight,
    }
}

unsafe fn dpi_of(hwnd: HWND) -> f32 {
    (GetDpiForWindow(hwnd).max(96) as f32 / 96.0).clamp(0.5, 4.0)
}

#[path = "record_webcam_preview_proc.rs"]
mod preview_window;
use preview_window::{paint_bubble, preview_proc, reposition};

unsafe fn compute_layout(hwnd: HWND, r: RECT, style: PipStyle) -> (i32, i32, POINT) {
    let dpi = dpi_of(hwnd);
    let pad = (6.0 * dpi).ceil() as i32;
    let (rw, rh) = (
        (r.right - r.left).max(16) as u32,
        (r.bottom - r.top).max(16) as u32,
    );
    let d = pip_diameter(rw, rh, dpi, style.size) as i32;
    let [rx, ry, _, _] = pip_rect_on_canvas(rw, rh, dpi, style, style.corner.target_uv());
    (
        d + pad * 2,
        pad,
        POINT {
            x: r.left + rx - pad,
            y: r.top + ry - pad,
        },
    )
}

impl WebcamPreview {
    pub(in crate::desktop::record_entry) unsafe fn spawn(
        hud: HWND,
        region: RECT,
        flags: Arc<Controls>,
    ) -> Result<Self> {
        static REG: OnceLock<()> = OnceLock::new();
        let inst = HINSTANCE(GetModuleHandleW(None)?.0);
        REG.get_or_init(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(preview_proc),
                hInstance: inst,
                lpszClassName: CLS,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });
        let (side, pad, pos) = compute_layout(hud, region, style_of(&flags));
        let state = PreviewState {
            hud_hwnd: hud,
            flags,
            region: Cell::new(region),
            win_pad: Cell::new((side, pad)),
            last_paint: Cell::new((0, 0)),
            bitmap: RefCell::new(None),
            drag: Cell::new(None),
        };
        let raw = Box::into_raw(Box::new(state));
        let ex = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex,
            CLS,
            w!("Otter Webcam"),
            WS_POPUP,
            pos.x,
            pos.y,
            side,
            side,
            Some(hud),
            None,
            Some(inst),
            Some(raw.cast()),
        )
        .inspect_err(|_| drop(Box::from_raw(raw)))?;
        let preview = Self { hwnd, raw };
        let _ = SetPropW(hwnd, w!("NonRudeHWND"), Some(HANDLE(1usize as _)));
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let mut aff = 0;
        if GetWindowDisplayAffinity(hwnd, &mut aff).is_err() || aff != WDA_EXCLUDEFROMCAPTURE.0 {
            return Err(Error::from(E_ACCESSDENIED));
        }
        paint_bubble(hwnd, &*raw, Some(pos))?;
        if SetTimer(Some(hwnd), TICK_ID, 33, None) == 0 {
            return Err(Error::from_win32());
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(preview)
    }
    pub(in crate::desktop::record_entry) fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub(super) unsafe fn sync_region(&self, region: RECT) {
        let st = &*self.raw;
        if st.region.replace(region) != region && st.drag.get().is_none() {
            reposition(self.hwnd, st, false);
        }
    }
    pub(super) unsafe fn sync_style(&self) {
        reposition(self.hwnd, &*self.raw, true);
    }
    #[cfg(test)]
    pub(in crate::desktop::record_entry) fn current_style(&self) -> PipStyle {
        unsafe { style_of(&(*self.raw).flags) }
    }
}

impl Drop for WebcamPreview {
    fn drop(&mut self) {
        unsafe {
            if GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) == self.raw as isize {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = KillTimer(Some(self.hwnd), TICK_ID);
                if GetCapture() == self.hwnd {
                    let _ = ReleaseCapture();
                }
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}
