//! Layered obsidian + `#D9FF38` edge-dock pill HWND shared by static and Live edge-hidden pins.
//! Flush against the docked screen/taskbar edge with smooth rounded desktop-facing corners and a
//! centered neon-lime indicator bar; hovering peeks the pin and clicking pops it back to desktop.
use crate::software_dib::Bitmap;
use otter_core::{pin_edge_hide::Edge, pin_geometry::PinRect};
use std::{
    sync::Once,
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::*,
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            WindowsAndMessaging::*,
        },
    },
};

pub(in crate::desktop) const WM_EDGE_PILL_EVENT: u32 = WM_APP + 0x241;
pub(in crate::desktop) const EVENT_HOVER: usize = 0;
pub(in crate::desktop) const EVENT_CLICK: usize = 1;

const CLASS_NAME: PCWSTR = w!("Otter.Native.EdgeDockPill");
const NON_RUDE: PCWSTR = w!("NonRudeHWND");
const REARM_COOLDOWN: Duration = Duration::from_millis(220);
static REGISTER: Once = Once::new();

struct PillData {
    owner: HWND,
    edge: Edge,
    dpi: u32,
    accent_rgb: u32,
    hovered: bool,
    tracking: bool,
    require_exit: bool,
    shown_at: Option<Instant>,
}

unsafe fn cursor_near(rect: PinRect) -> bool {
    let mut pt = POINT::default();
    GetCursorPos(&mut pt).is_ok()
        && pt.x >= rect.x - 4
        && pt.x <= rect.x + rect.width as i32 + 4
        && pt.y >= rect.y - 4
        && pt.y <= rect.y + rect.height as i32 + 4
}

#[derive(Default)]
pub(in crate::desktop) struct EdgePill {
    hwnd: Option<HWND>,
    visible: bool,
}

impl EdgePill {
    pub(in crate::desktop) fn hwnd(&self) -> Option<HWND> {
        self.hwnd
            .filter(|&h| unsafe { IsWindow(Some(h)).as_bool() })
    }

    pub(in crate::desktop) unsafe fn show(
        &mut self,
        owner: HWND,
        edge: Edge,
        rect: PinRect,
        dpi: u32,
        accent_rgb: u32,
    ) -> Result<()> {
        let hwnd = match self.hwnd() {
            Some(h) => h,
            None => {
                let h = create_pill_hwnd(owner, edge, dpi, accent_rgb)?;
                self.hwnd = Some(h);
                h
            }
        };
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PillData;
        if !ptr.is_null() {
            (*ptr).owner = owner;
            (*ptr).edge = edge;
            (*ptr).dpi = dpi.max(96);
            (*ptr).accent_rgb = accent_rgb;
            (*ptr).hovered = false;
            (*ptr).tracking = false;
            // If the cursor is already sitting over the pill when retracting/docking completes,
            // wait for pointer exit before hover-popping again so the pin never bounces back out.
            (*ptr).require_exit = cursor_near(rect);
            (*ptr).shown_at = Some(Instant::now());
        }
        paint_pill(hwnd, edge, rect, dpi.max(96), accent_rgb, false)?;
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        self.visible = true;
        Ok(())
    }

    pub(in crate::desktop) unsafe fn set_accent(&mut self, accent_rgb: u32) {
        if !self.visible {
            return;
        }
        let Some(hwnd) = self.hwnd() else {
            return;
        };
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PillData;
        if !ptr.is_null() && (*ptr).accent_rgb != accent_rgb {
            (*ptr).accent_rgb = accent_rgb;
            repaint_current(hwnd, &*ptr);
        }
    }

    pub(in crate::desktop) unsafe fn hide(&mut self) {
        self.visible = false;
        if let Some(hwnd) = self.hwnd() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }

    pub(in crate::desktop) unsafe fn destroy(&mut self) {
        self.visible = false;
        if let Some(hwnd) = self.hwnd.take() {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

impl Drop for EdgePill {
    fn drop(&mut self) {
        unsafe {
            self.destroy();
        }
    }
}

unsafe fn register_class() {
    REGISTER.call_once(|| {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}

unsafe fn create_pill_hwnd(owner: HWND, edge: Edge, dpi: u32, accent_rgb: u32) -> Result<HWND> {
    register_class();
    let inst = GetModuleHandleW(None)?;
    let data = Box::into_raw(Box::new(PillData {
        owner,
        edge,
        dpi: dpi.max(96),
        accent_rgb,
        hovered: false,
        tracking: false,
        require_exit: false,
        shown_at: None,
    }));
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        CLASS_NAME,
        w!(""),
        WS_POPUP,
        0,
        0,
        12,
        80,
        None,
        None,
        Some(inst.into()),
        Some(data.cast()),
    );
    match hwnd {
        Ok(h) => {
            let _ = SetPropW(h, NON_RUDE, Some(HANDLE(1usize as *mut _)));
            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
            Ok(h)
        }
        Err(err) => {
            drop(Box::from_raw(data));
            Err(err)
        }
    }
}

unsafe fn paint_pill(
    hwnd: HWND,
    edge: Edge,
    rect: PinRect,
    dpi: u32,
    accent_rgb: u32,
    hovered: bool,
) -> Result<()> {
    let (w, h) = (rect.width.max(4) as i32, rect.height.max(4) as i32);
    let dib = Bitmap::new(D2D_SIZE_U {
        width: w as u32,
        height: h as u32,
    })?;
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let rt = factory.CreateDCRenderTarget(&props)?;
    let bounds = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    rt.BindDC(dib.dc(), &bounds)?;
    let scale = dpi.max(96) as f32 / 96.0;
    let (wf, hf) = (w as f32, h as f32);
    let rad = (5.5 * scale).min(wf.min(hf) * 0.48);
    let inset = (0.75 * scale).max(0.5);

    // Shift the rounded rect off the docked screen edge by `rad + inset` so the screen-facing
    // side stays dead-flat while the 3 desktop-facing sides show crisp AA rounded corners + border.
    let body_rect = match edge {
        Edge::Left => D2D_RECT_F {
            left: -(rad + inset),
            top: inset,
            right: wf - inset,
            bottom: hf - inset,
        },
        Edge::Right => D2D_RECT_F {
            left: inset,
            top: inset,
            right: wf + rad + inset,
            bottom: hf - inset,
        },
        Edge::Top => D2D_RECT_F {
            left: inset,
            top: -(rad + inset),
            right: wf - inset,
            bottom: hf - inset,
        },
        Edge::Bottom => D2D_RECT_F {
            left: inset,
            top: inset,
            right: wf - inset,
            bottom: hf + rad + inset,
        },
    };
    let body = D2D1_ROUNDED_RECT {
        rect: body_rect,
        radiusX: rad,
        radiusY: rad,
    };

    let vertical = matches!(edge, Edge::Left | Edge::Right);
    let bar_thick = (2.8 * scale).clamp(2.0, wf.min(hf) * 0.36);
    let bar_len = (if vertical { hf } else { wf } * if hovered { 0.46 } else { 0.38 }).max(14.0);
    let cx = wf * 0.5;
    let cy = hf * 0.5;
    let bar_rect = |thick: f32, len: f32| {
        let rr = thick * 0.5;
        let rect = if vertical {
            D2D_RECT_F {
                left: cx - thick * 0.5,
                top: cy - len * 0.5,
                right: cx + thick * 0.5,
                bottom: cy + len * 0.5,
            }
        } else {
            D2D_RECT_F {
                left: cx - len * 0.5,
                top: cy - thick * 0.5,
                right: cx + len * 0.5,
                bottom: cy + thick * 0.5,
            }
        };
        D2D1_ROUNDED_RECT {
            rect,
            radiusX: rr,
            radiusY: rr,
        }
    };

    let (ar, ag, ab) = otter_core::group_palette::rgb_channels(accent_rgb);
    let bg = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 0.043,
            g: 0.059,
            b: 0.082,
            a: if hovered { 0.98 } else { 0.94 },
        },
        None,
    )?;
    let border = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: ar,
            g: ag,
            b: ab,
            a: if hovered { 0.92 } else { 0.56 },
        },
        None,
    )?;
    let glow = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: ar,
            g: ag,
            b: ab,
            a: if hovered { 0.32 } else { 0.18 },
        },
        None,
    )?;
    let bar_brush = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: ar,
            g: ag,
            b: ab,
            a: 0.98,
        },
        None,
    )?;

    rt.BeginDraw();
    rt.Clear(Some(&D2D1_COLOR_F::default()));
    rt.FillRoundedRectangle(&body, &bg);
    rt.DrawRoundedRectangle(&body, &border, (1.05 * scale).max(1.0), None);
    let halo = bar_rect(bar_thick + 2.4 * scale, bar_len + 2.0 * scale);
    rt.FillRoundedRectangle(&halo, &glow);
    let bar = bar_rect(bar_thick, bar_len);
    rt.FillRoundedRectangle(&bar, &bar_brush);
    rt.EndDraw(None, None).map_err(Error::from)?;

    let pt_dst = POINT {
        x: rect.x,
        y: rect.y,
    };
    let size = SIZE { cx: w, cy: h };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(
        hwnd,
        None,
        Some(&pt_dst),
        Some(&size),
        Some(dib.dc()),
        Some(&pt_src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    )
}

unsafe fn repaint_current(hwnd: HWND, data: &PillData) {
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_ok() {
        let rect = PinRect {
            x: rc.left,
            y: rc.top,
            width: (rc.right - rc.left).max(4) as u32,
            height: (rc.bottom - rc.top).max(4) as u32,
        };
        let _ = paint_pill(
            hwnd,
            data.edge,
            rect,
            data.dpi,
            data.accent_rgb,
            data.hovered,
        );
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PillData;
            if !ptr.is_null() {
                let d = &mut *ptr;
                if !d.tracking {
                    d.tracking = true;
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
                if d.require_exit {
                    return LRESULT(0);
                }
                if d.shown_at.is_some_and(|t| t.elapsed() < REARM_COOLDOWN) {
                    return LRESULT(0);
                }
                if !d.hovered {
                    d.hovered = true;
                    repaint_current(hwnd, d);
                    if IsWindow(Some(d.owner)).as_bool() {
                        let _ = PostMessageW(
                            Some(d.owner),
                            WM_EDGE_PILL_EVENT,
                            WPARAM(EVENT_HOVER),
                            LPARAM(0),
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PillData;
            if !ptr.is_null() {
                let d = &mut *ptr;
                d.tracking = false;
                d.require_exit = false;
                if d.hovered {
                    d.hovered = false;
                    repaint_current(hwnd, d);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PillData;
            if !ptr.is_null() {
                let d = &*ptr;
                if IsWindow(Some(d.owner)).as_bool() {
                    let _ = PostMessageW(
                        Some(d.owner),
                        WM_EDGE_PILL_EVENT,
                        WPARAM(EVENT_CLICK),
                        LPARAM(0),
                    );
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut PillData;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
