//! Protected non-activating in-place A/B Compare overlay (`WS_POPUP`) covering the Pin's image
//! viewport when `额外展开` is OFF. Users manually drag the vertical `◄┃►` wipe divider while
//! Side B updates live as individual task rows change their acceptance state.
use super::target::{dip_px, sync_popup_z_above_owner, topmost_ex_style};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    desktop::{
        button_visual_scheme::d2d_color,
        chrome_skin as skin, host_lifetime,
        image::Image,
        pin_layer_tree_paint::{gdi_rgb, with_d2d},
        State,
    },
    ui_text::{self, text as tr},
};
use std::{cell::Cell, rc::Rc, sync::OnceLock};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

struct AbRoute {
    hwnd: Cell<HWND>,
    owner: Cell<HWND>,
    dragging: Cell<bool>,
}

impl crate::desktop::strip_theme::Themed for AbRoute {
    unsafe fn repaint(&self, _: neuro_mini_ui::theme::Graphite) -> Result<()> {
        let hwnd = self.hwnd.get();
        if !hwnd.is_invalid() && IsWindowVisible(hwnd).as_bool() {
            InvalidateRect(Some(hwnd), None, false).ok()?;
        }
        Ok(())
    }
}

pub(in crate::desktop) struct AbOverlayWindow {
    route: Rc<AbRoute>,
}

impl AbOverlayWindow {
    pub(in crate::desktop) unsafe fn new(owner: HWND) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Otter.Native.SpatialAiAbOverlay");
        static CLASS: OnceLock<std::result::Result<(), windows::core::HRESULT>> = OnceLock::new();
        CLASS
            .get_or_init(|| {
                let wc = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(ab_proc),
                    hCursor: LoadCursorW(None, IDC_SIZEWE).unwrap_or_default(),
                    ..Default::default()
                };
                if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    Err(Error::from_win32().code())
                } else {
                    Ok(())
                }
            })
            .map_err(Error::from)?;

        let route = Rc::new(AbRoute {
            hwnd: Cell::new(HWND::default()),
            owner: Cell::new(owner),
            dragging: Cell::new(false),
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | topmost_ex_style(owner),
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            64,
            64,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        route.hwnd.set(hwnd);
        let raw = Rc::into_raw(route.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let overlay = Self { route };
        crate::desktop::strip_theme::watch(&overlay.route)?;
        Ok(overlay)
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.route.hwnd.get()
    }

    pub(in crate::desktop) unsafe fn hide(&self) {
        let h = self.hwnd();
        if !h.is_invalid() && IsWindowVisible(h).as_bool() {
            if self.route.dragging.replace(false) && GetCapture() == h {
                let _ = ReleaseCapture();
            }
            let _ = ShowWindow(h, SW_HIDE);
        }
    }

    pub(in crate::desktop) unsafe fn present_over_pin(&self, owner: HWND) -> Result<()> {
        let h = self.hwnd();
        self.route.owner.set(owner);
        let Some(rc) = client_screen_rect(owner) else {
            return Ok(());
        };
        let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
        let z = sync_popup_z_above_owner(h, owner);
        let _ = SetWindowPos(
            h,
            Some(z),
            rc.left,
            rc.top,
            (rc.right - rc.left).max(1),
            (rc.bottom - rc.top).max(1),
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(h), None, false);
        Ok(())
    }

    pub(in crate::desktop) unsafe fn invalidate(&self) {
        let h = self.hwnd();
        if !h.is_invalid() && IsWindowVisible(h).as_bool() {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }

    pub(in crate::desktop) unsafe fn moving_rect(
        &self,
        owner: HWND,
        proposed: RECT,
    ) -> Option<(HWND, RECT)> {
        let h = self.hwnd();
        if h.is_invalid() || !IsWindowVisible(h).as_bool() {
            return None;
        }
        let mut old_win = RECT::default();
        GetWindowRect(owner, &mut old_win).ok()?;
        let cur = client_screen_rect(owner)?;
        let dx = proposed.left - old_win.left;
        let dy = proposed.top - old_win.top;
        Some((
            h,
            RECT {
                left: cur.left + dx,
                top: cur.top + dy,
                right: cur.right + dx,
                bottom: cur.bottom + dy,
            },
        ))
    }
}

impl Drop for AbOverlayWindow {
    fn drop(&mut self) {
        let h = self.route.hwnd.replace(HWND::default());
        if !h.is_invalid() {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
    }
}

unsafe fn client_screen_rect(owner: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    let mut origin = POINT::default();
    GetClientRect(owner, &mut area).ok()?;
    if area.right <= 0 || area.bottom <= 0 || !ClientToScreen(owner, &mut origin).as_bool() {
        return None;
    }
    Some(RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + area.right,
        bottom: origin.y + area.bottom,
    })
}

unsafe fn blit_image_clipped(hdc: HDC, dst_w: i32, dst_h: i32, clip: RECT, im: &Image) {
    if im.width == 0 || im.height == 0 || clip.right <= clip.left || clip.bottom <= clip.top {
        return;
    }
    let saved = SaveDC(hdc);
    let _ = IntersectClipRect(hdc, clip.left, clip.top, clip.right, clip.bottom);
    let _ = SetStretchBltMode(hdc, HALFTONE);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: im.width as i32,
            biHeight: -(im.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let _ = StretchDIBits(
        hdc,
        0,
        0,
        dst_w,
        dst_h,
        0,
        0,
        im.width as i32,
        im.height as i32,
        Some(im.pixels.as_ptr() as *const core::ffi::c_void),
        &bmi,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
    let _ = RestoreDC(hdc, saved);
}

unsafe fn paint_ab(hwnd: HWND, owner_state: Option<&State>) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let s = dpi as f32 / 96.0;

    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp.into());

    let bg = CreateSolidBrush(gdi_rgb(skin::background()));
    FillRect(mem, &rc, bg);
    let _ = DeleteObject(bg.into());
    let selected = skin::face(
        neuro_mini_ui::theme::Face::Segment { selected: true },
        true,
        false,
        false,
        false,
    );

    if let Some(st) = owner_state {
        if let Ok(sess) = st.pin_ai_spatial.try_borrow() {
            if let Some(rev) = sess.review.as_ref() {
                let split_x = ((w as f32) * rev.split_ratio.clamp(0.04, 0.96)).round() as i32;
                let left_clip = RECT {
                    left: 0,
                    top: 0,
                    right: split_x.clamp(0, w),
                    bottom: h,
                };
                let right_clip = RECT {
                    left: split_x.clamp(0, w),
                    top: 0,
                    right: w,
                    bottom: h,
                };
                blit_image_clipped(mem, w, h, left_clip, &rev.before_preview);
                blit_image_clipped(mem, w, h, right_clip, &rev.composite);

                let total_rev = sess.tasks.iter().filter(|t| t.is_review()).count();
                let approved_rev = sess.tasks.iter().filter(|t| t.is_approved()).count();
                let badge_a = tr("pin-ai-ab-before");
                let badge_b = ui_text::format2(
                    "pin-ai-ab-after",
                    "approved",
                    approved_rev,
                    "total",
                    total_rev,
                );

                let pad = dip_px(6, dpi);
                let bh = dip_px(20, dpi);
                let rc_a = RECT {
                    left: pad,
                    top: pad,
                    right: pad + dip_px(64, dpi),
                    bottom: pad + bh,
                };
                let rc_b = RECT {
                    left: (w - pad - dip_px(96, dpi)).max(rc_a.right + pad),
                    top: pad,
                    right: w - pad,
                    bottom: pad + bh,
                };
                let grip_w = dip_px(34, dpi);
                let grip_h = dip_px(20, dpi);
                let grip = RECT {
                    left: split_x - grip_w / 2,
                    top: h / 2 - grip_h / 2,
                    right: split_x + grip_w / 2,
                    bottom: h / 2 + grip_h / 2,
                };

                let _ = with_d2d(|rt| {
                    if rt.BindDC(mem, &rc).is_ok() {
                        rt.BeginDraw();
                        if let Ok(brush) =
                            rt.CreateSolidColorBrush(&d2d_color(skin::accent(), 1.0), None)
                        {
                            // Vertical wipe line
                            rt.DrawLine(
                                D2D_POINT_2F {
                                    x: split_x as f32,
                                    y: 0.0,
                                },
                                D2D_POINT_2F {
                                    x: split_x as f32,
                                    y: h as f32,
                                },
                                &brush,
                                1.6 * s,
                                None,
                            );

                            let pill = |r: RECT, bg: u32, bd: u32, rad: f32| {
                                let rr = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: r.left as f32,
                                        top: r.top as f32,
                                        right: r.right as f32,
                                        bottom: r.bottom as f32,
                                    },
                                    radiusX: rad,
                                    radiusY: rad,
                                };
                                brush.SetColor(&d2d_color(bg, 1.0));
                                rt.FillRoundedRectangle(&rr, &brush);
                                brush.SetColor(&d2d_color(bd, 1.0));
                                rt.DrawRoundedRectangle(&rr, &brush, 1.2 * s, None);
                            };
                            pill(rc_a, skin::panel(), skin::edge(), 4.0 * s);
                            pill(rc_b, selected.fill, selected.ink, 4.0 * s);
                            pill(grip, skin::panel(), skin::accent(), 10.0 * s);
                        }
                        let _ = rt.EndDraw(None, None);
                    }
                });

                SetBkMode(mem, TRANSPARENT);
                let font = CreateFontW(
                    -dip_px(11, dpi),
                    0,
                    0,
                    0,
                    FW_SEMIBOLD.0 as i32,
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
                let old_f = SelectObject(mem, font.into());
                let draw_lbl = |txt: &str, mut r: RECT, fg: u32| {
                    SetTextColor(mem, gdi_rgb(fg));
                    let mut wide: Vec<u16> = txt.encode_utf16().collect();
                    let _ = DrawTextW(
                        mem,
                        &mut wide,
                        &mut r,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                };
                draw_lbl(badge_a, rc_a, skin::text());
                draw_lbl(&badge_b, rc_b, selected.ink);
                draw_lbl("◄┃►", grip, skin::accent());
                let _ = SelectObject(mem, old_f);
                let _ = DeleteObject(font.into());
            }
        }
    }

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    let _ = SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn update_split_from_x(hwnd: HWND, owner_state: Option<&State>, x: i32) {
    let Some(st) = owner_state else {
        return;
    };
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 1 {
        return;
    }
    let ratio = (x as f32 / rc.right as f32).clamp(0.04, 0.96);
    if let Ok(mut s) = st.pin_ai_spatial.try_borrow_mut() {
        if let Some(rev) = s.review.as_mut() {
            rev.split_ratio = ratio;
        }
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe extern "system" fn ab_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AbRoute;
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
    let owner = route.owner.get();
    let owner_state = (!owner.is_invalid() && host_lifetime::owns(owner))
        .then(|| (GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State).as_ref())
        .flatten();

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_ab(hwnd, owner_state);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            route.dragging.set(true);
            SetCapture(hwnd);
            update_split_from_x(hwnd, owner_state, lp.0 as i16 as i32);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if route.dragging.get() {
                update_split_from_x(hwnd, owner_state, lp.0 as i16 as i32);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if route.dragging.replace(false) {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            route.dragging.set(false);
            if msg == WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
