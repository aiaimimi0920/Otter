//! Non-exporting, capture-excluded auxiliary circular AI prompt button (`✦`) floating above the Pin.
//! Appears at the bottom-right of selected/created controls or the whole Pin, smoothly fades out
//! after ~2.4s of inactivity, and vanishes instantaneously (0ms) when switching targets.
use super::{
    panel_paint::chrome::Tooltip,
    target::{dip_px, sync_popup_z_above_owner, topmost_ex_style},
    WM_AI_ORB_CLICKED,
};
use crate::desktop::{chrome_skin as skin, strip_theme};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::Cell,
    rc::Rc,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::core::{w, Error, Result};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};

const TIMER_FADE: usize = 0x51a1;
const IDLE_BEFORE_FADE: Duration = Duration::from_millis(2400);
const FADE_DURATION: Duration = Duration::from_millis(1250);
const ORB_DIP: i32 = 28;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_ai_orb_pixels_tests.rs"]
mod tests;

struct OrbRoute {
    hwnd: Cell<HWND>,
    owner: Cell<HWND>,
    shown_at: Cell<Instant>,
    hovered: Cell<bool>,
    alpha: Cell<u8>,
    size_px: Cell<i32>,
    clicked: Cell<bool>,
    pressed: Cell<bool>,
    tooltip: Tooltip,
}

impl strip_theme::Themed for OrbRoute {
    unsafe fn repaint(&self, theme: neuro_mini_ui::theme::Graphite) -> Result<()> {
        let hwnd = self.hwnd.get();
        if hwnd.is_invalid() {
            return Ok(());
        }
        self.tooltip.style(theme)?;
        if IsWindowVisible(hwnd).as_bool() {
            let mut rc = RECT::default();
            GetWindowRect(hwnd, &mut rc)?;
            present_orb_layered(
                hwnd,
                POINT {
                    x: rc.left,
                    y: rc.top,
                },
                self.size_px.get(),
                self.alpha.get(),
                self.hovered.get(),
            )?;
        }
        Ok(())
    }
}

pub(in crate::desktop) struct OrbWindow {
    route: Rc<OrbRoute>,
}

impl OrbWindow {
    pub(in crate::desktop) unsafe fn new(owner: HWND) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Otter.Native.SpatialAiOrb");
        static CLASS: OnceLock<std::result::Result<(), windows::core::HRESULT>> = OnceLock::new();
        CLASS
            .get_or_init(|| {
                let wc = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(orb_proc),
                    hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                    ..Default::default()
                };
                if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    Err(Error::from_win32().code())
                } else {
                    Ok(())
                }
            })
            .map_err(Error::from)?;

        let route = Rc::new(OrbRoute {
            hwnd: Cell::new(HWND::default()),
            owner: Cell::new(owner),
            shown_at: Cell::new(Instant::now()),
            hovered: Cell::new(false),
            alpha: Cell::new(255),
            size_px: Cell::new(ORB_DIP),
            clicked: Cell::new(false),
            pressed: Cell::new(false),
            tooltip: Tooltip::default(),
        });
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | topmost_ex_style(owner),
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            ORB_DIP,
            ORB_DIP,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        route.hwnd.set(hwnd);
        let raw = Rc::into_raw(route.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let orb = Self { route };
        orb.route.tooltip.attach(hwnd, instance)?;
        strip_theme::watch(&orb.route)?;
        Ok(orb)
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.route.hwnd.get()
    }

    pub(in crate::desktop) fn is_visible(&self) -> bool {
        let h = self.hwnd();
        !h.is_invalid() && unsafe { IsWindowVisible(h).as_bool() }
    }

    pub(in crate::desktop) fn take_clicked(&self) -> bool {
        self.route.clicked.replace(false)
    }

    /// Instantaneous 0ms hide when switching targets, starting a drag, or toggling Auto AI Hint OFF.
    pub(in crate::desktop) unsafe fn hide_instant(&self) {
        let h = self.hwnd();
        if !h.is_invalid() {
            let _ = KillTimer(Some(h), TIMER_FADE);
            self.route.hovered.set(false);
            self.route.pressed.set(false);
            if GetCapture() == h {
                let _ = ReleaseCapture();
            }
            self.route.tooltip.show(None);
            self.route.alpha.set(0);
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }

    pub(in crate::desktop) unsafe fn show_at(&self, owner: HWND, origin: POINT) -> Result<()> {
        let h = self.hwnd();
        if h.is_invalid() {
            return Ok(());
        }
        self.route.owner.set(owner);
        let dpi = GetDpiForWindow(owner).max(96);
        let side = dip_px(ORB_DIP, dpi).max(20);
        self.route.size_px.set(side);
        self.route.alpha.set(255);
        self.route.shown_at.set(Instant::now());
        self.route.clicked.set(false);
        let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
        present_orb_layered(h, origin, side, 255, self.route.hovered.get())?;
        let z = sync_popup_z_above_owner(h, owner);
        let _ = SetWindowPos(
            h,
            Some(z),
            origin.x,
            origin.y,
            side,
            side,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
        );
        let _ = SetTimer(Some(h), TIMER_FADE, 32, None);
        Ok(())
    }

    pub(in crate::desktop) unsafe fn move_to(&self, owner: HWND, origin: POINT) {
        let h = self.hwnd();
        if h.is_invalid() || !IsWindowVisible(h).as_bool() {
            return;
        }
        let dpi = GetDpiForWindow(owner).max(96);
        let side = dip_px(ORB_DIP, dpi).max(20);
        self.route.size_px.set(side);
        let _ = present_orb_layered(
            h,
            origin,
            side,
            self.route.alpha.get(),
            self.route.hovered.get(),
        );
        let z = sync_popup_z_above_owner(h, owner);
        let _ = SetWindowPos(
            h,
            Some(z),
            origin.x,
            origin.y,
            side,
            side,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

impl Drop for OrbWindow {
    fn drop(&mut self) {
        let h = self.route.hwnd.replace(HWND::default());
        if !h.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(h), TIMER_FADE);
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
    }
}

unsafe fn present_orb_layered(
    hwnd: HWND,
    pos: POINT,
    side: i32,
    alpha: u8,
    hovered: bool,
) -> Result<()> {
    let screen_dc = GetDC(None);
    if screen_dc.is_invalid() {
        return Err(Error::from_win32());
    }
    let mem_dc = CreateCompatibleDC(Some(screen_dc));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
    let dib = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
        Ok(dib) => dib,
        Err(e) => {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return Err(e);
        }
    };
    let old = SelectObject(mem_dc, dib.into());
    if !bits.is_null() {
        let buf = core::slice::from_raw_parts_mut(bits as *mut u8, (side * side * 4) as usize);
        rasterize_orb_argb(buf, side, hovered);
    }
    let dst_pt = pos;
    let size = SIZE { cx: side, cy: side };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let result = UpdateLayeredWindow(
        hwnd,
        Some(screen_dc),
        Some(&dst_pt),
        Some(&size),
        Some(mem_dc),
        Some(&src_pt),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    let _ = SelectObject(mem_dc, old);
    let _ = DeleteObject(dib.into());
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(None, screen_dc);
    result
}

/// Software 4x supersampled circle + 4-point AI star glyph (`✦`) in 100% solid opaque premultiplied BGRA.
fn rasterize_orb_argb(buf: &mut [u8], side: i32, hovered: bool) {
    buf.fill(0);
    let c = side as f32 * 0.5;
    let outer_r = c - 0.6;
    let s = side as f32 / ORB_DIP as f32;
    let ring_r = outer_r - s;
    let inner_r = ring_r - s;
    let bgr = |rgb: u32| [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8];
    let bg = bgr(if hovered { skin::hot() } else { skin::panel() });
    let border = bgr(if hovered {
        skin::accent()
    } else {
        skin::edge()
    });
    let star = bgr(skin::accent());
    let halo = bgr(skin::background());

    for y in 0..side {
        for x in 0..side {
            let mut cov_outer = 0u32;
            let mut cov_ring = 0u32;
            let mut cov_inner = 0u32;
            let mut cov_star = 0u32;
            for sy in 0..2 {
                for sx in 0..2 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.5 - c;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.5 - c;
                    let d = (px * px + py * py).sqrt();
                    if d <= outer_r {
                        cov_outer += 1;
                    }
                    if d <= ring_r {
                        cov_ring += 1;
                    }
                    if d <= inner_r {
                        cov_inner += 1;
                    }
                    let nr = inner_r * 0.56;
                    let ax = px.abs() / nr.max(1.0);
                    let ay = py.abs() / nr.max(1.0);
                    if ax.powf(0.58) + ay.powf(0.58) <= 0.96 {
                        cov_star += 1;
                    }
                }
            }
            if cov_outer == 0 {
                continue;
            }
            let a = (cov_outer * 255) / 4;
            let mut rgb = halo;
            if cov_ring > 0 {
                rgb = border;
            }
            if cov_inner > 0 {
                let t = (cov_inner * 255) / 4;
                for i in 0..3 {
                    rgb[i] = ((u32::from(bg[i]) * t + u32::from(rgb[i]) * (255 - t)) / 255) as u8;
                }
            }
            if cov_star > 0 {
                let t = (cov_star * 255) / 4;
                for i in 0..3 {
                    rgb[i] = ((u32::from(star[i]) * t + u32::from(rgb[i]) * (255 - t)) / 255) as u8;
                }
            }
            let idx = ((y * side + x) * 4) as usize;
            buf[idx] = ((u32::from(rgb[0]) * a + 127) / 255) as u8;
            buf[idx + 1] = ((u32::from(rgb[1]) * a + 127) / 255) as u8;
            buf[idx + 2] = ((u32::from(rgb[2]) * a + 127) / 255) as u8;
            buf[idx + 3] = a as u8;
        }
    }
}

unsafe extern "system" fn orb_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const OrbRoute;
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !ptr.is_null() {
            (*ptr).hwnd.set(HWND::default());
            drop(Rc::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Some(route) = ptr.as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if !route.hovered.replace(true) {
                route.tooltip.show(Some(crate::ui_text::text("pin-ai-orb")));
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                route.alpha.set(255);
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    let _ = present_orb_layered(
                        hwnd,
                        POINT {
                            x: rc.left,
                            y: rc.top,
                        },
                        route.size_px.get(),
                        255,
                        true,
                    );
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            route.tooltip.show(None);
            route.pressed.set(false);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            route.hovered.set(false);
            route.shown_at.set(Instant::now());
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_ok() {
                let _ = present_orb_layered(
                    hwnd,
                    POINT {
                        x: rc.left,
                        y: rc.top,
                    },
                    route.size_px.get(),
                    route.alpha.get(),
                    false,
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            route.pressed.set(true);
            let _ = SetCapture(hwnd);
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            route.pressed.set(false);
            if msg == WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !route.pressed.take() || GetCapture() != hwnd {
                return LRESULT(0);
            }
            let _ = ReleaseCapture();
            let side = route.size_px.get();
            let x = lp.0 as i16 as i32;
            let y = (lp.0 >> 16) as i16 as i32;
            if !(0..side).contains(&x) || !(0..side).contains(&y) {
                return LRESULT(0);
            }
            route.tooltip.show(None);
            route.clicked.set(true);
            let _ = KillTimer(Some(hwnd), TIMER_FADE);
            let _ = ShowWindow(hwnd, SW_HIDE);
            let owner = route.owner.get();
            if !owner.is_invalid() {
                let _ = PostMessageW(Some(owner), WM_AI_ORB_CLICKED, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_FADE => {
            if route.hovered.get() {
                return LRESULT(0);
            }
            let elapsed = route.shown_at.get().elapsed();
            if elapsed < IDLE_BEFORE_FADE {
                return LRESULT(0);
            }
            let fade_elapsed = elapsed - IDLE_BEFORE_FADE;
            if fade_elapsed >= FADE_DURATION {
                let _ = KillTimer(Some(hwnd), TIMER_FADE);
                route.alpha.set(0);
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
            let remain = 1.0 - (fade_elapsed.as_secs_f32() / FADE_DURATION.as_secs_f32());
            let next_alpha = (remain.clamp(0.0, 1.0) * 255.0).round() as u8;
            if next_alpha != route.alpha.replace(next_alpha) {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    let _ = present_orb_layered(
                        hwnd,
                        POINT {
                            x: rc.left,
                            y: rc.top,
                        },
                        route.size_px.get(),
                        next_alpha,
                        false,
                    );
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
