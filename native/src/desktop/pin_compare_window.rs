//! Modeless protected observer. Closing either source does not own this HWND.
//! Closing this HWND drops its channels, pixel leases and cancellation guard.
use super::*;
use std::cell::{Cell, RefCell};
use windows::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_compare_entry_tests.rs"]
mod tests;
#[path = "pin_compare_view.rs"]
mod view;
struct Route {
    hwnd: Cell<Option<HWND>>,
    view: RefCell<Option<view::View>>,
}
pub(in super::super) struct Window {
    route: Box<Route>,
}
impl Window {
    pub(super) unsafe fn open(sources: [stitch::Source; 2]) -> Result<Self> {
        Self::open_with(sources, None)
    }
    pub(super) unsafe fn open_with(
        sources: [stitch::Source; 2],
        node: Option<&'static crate::desktop::art_bundled::Definition>,
    ) -> Result<Self> {
        Self::open_view(|| view::View::new(sources, node))
    }
    pub(super) unsafe fn open_images(images: [crate::desktop::image::Image; 2]) -> Result<Self> {
        Self::open_view(|| Ok(view::View::from_images(images)))
    }
    #[cfg(test)]
    pub(in super::super) unsafe fn foreground_wipe_split(
        &self,
        images: &[crate::desktop::image::Image; 2],
    ) -> std::result::Result<Option<(HWND, f64)>, String> {
        let Some(hwnd) = self.route.hwnd.get() else {
            return Err("comparison window closed before both drags".into());
        };
        let view = self.route.view.borrow();
        let view = view.as_ref().ok_or("comparison view missing")?;
        let frames = view.frames.as_ref().ok_or("comparison frames missing")?;
        if !frames.iter().zip(images).all(|(frame, image)| {
            (frame.width, frame.height) == (image.width, image.height)
                && frame.pixels.same_storage(&image.pixels)
        }) {
            return Err("comparison did not retain both formal pixel buffers".into());
        }
        Ok((GetForegroundWindow() == hwnd
            && IsWindowVisible(hwnd).as_bool()
            && view.drag.is_none()
            && GetCapture() != hwnd
            && !view.horizontal
            && view.blink.is_none())
        .then_some((hwnd, view.split)))
    }
    unsafe fn open_view(build: impl FnOnce() -> Result<view::View>) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Otter.Native.PixelCompare");
        static CLASS: std::sync::OnceLock<std::result::Result<(), windows::core::HRESULT>> =
            std::sync::OnceLock::new();
        CLASS
            .get_or_init(|| {
                if RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(procedure),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    ..Default::default()
                }) == 0
                {
                    Err(Error::from_win32().code())
                } else {
                    Ok(())
                }
            })
            .map_err(Error::from)?;
        let window = Self {
            route: Box::new(Route {
                hwnd: Cell::new(None),
                view: RefCell::new(None),
            }),
        };
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            &HSTRING::from(crate::ui_text::text("compare-controls")),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            760,
            500,
            None,
            None,
            Some(instance),
            None,
        )?;
        window.route.hwnd.set(Some(hwnd));
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&*window.route as *const Route) as isize,
        );
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let view = build()?;
        let ready = view.frames.is_some();
        let title = ready.then(|| view.title());
        *window.route.view.borrow_mut() = Some(view);
        if !ready && SetTimer(Some(hwnd), 1, 32, None) == 0 {
            return Err(Error::from_win32());
        }
        if let Some(title) = title {
            let _ = SetWindowTextW(hwnd, &HSTRING::from(title));
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        Ok(window)
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        if let Some(h) = self.route.hwnd.get() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Route;
    let Some(route) = ptr.as_ref() else {
        return DefWindowProcW(h, msg, w, l);
    };
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        route.hwnd.set(None);
        route.view.borrow_mut().take();
        return DefWindowProcW(h, msg, w, l);
    }
    if !matches!(
        msg,
        WM_PAINT
            | WM_TIMER
            | WM_KEYDOWN
            | WM_KEYUP
            | WM_KILLFOCUS
            | WM_CAPTURECHANGED
            | WM_CANCELMODE
            | WM_LBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_LBUTTONUP
            | WM_MBUTTONUP
            | WM_MOUSEMOVE
            | WM_MOUSEWHEEL
    ) {
        return DefWindowProcW(h, msg, w, l);
    }
    let mut r = RECT::default();
    let _ = GetClientRect(h, &mut r);
    let point = [l.0 as i16 as i32, (l.0 >> 16) as i16 as i32];
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        if let Some(v) = route.view.borrow().as_ref() {
            v.paint(dc, r);
        }
        let _ = EndPaint(h, &ps);
        return LRESULT(0);
    }
    let mut slot = route.view.borrow_mut();
    let Some(v) = slot.as_mut() else {
        return LRESULT(0);
    };
    let mut capture = None;
    let mut retitle = false;
    match msg {
        WM_TIMER => {
            if !v.poll() {
                return LRESULT(0);
            }
            if v.failed || v.frames.is_some() {
                let _ = KillTimer(Some(h), 1);
            }
            retitle = true;
        }
        WM_KEYDOWN => {
            match w.0 {
                0x20 => v.blink = Some(true),
                0x48 | 0x56 => {
                    v.horizontal = w.0 == 0x48;
                    v.blink = None;
                }
                0x41 if l.0 & (1 << 30) != 0 => return LRESULT(0),
                0x41 => v.toggle_alignment(),
                _ => return LRESULT(0),
            }
            retitle = true;
        }
        WM_KEYUP if w.0 == 0x20 => v.blink = Some(false),
        WM_KILLFOCUS if v.blink == Some(true) => v.blink = Some(false),
        WM_CAPTURECHANGED => v.drag = None,
        WM_CANCELMODE => {
            v.drag = None;
            capture = Some(false);
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            if v.drag.is_some() || !GetCapture().is_invalid() {
                return LRESULT(0);
            }
            let pan = msg == WM_MBUTTONDOWN;
            if !pan {
                v.blink = None;
                retitle = true;
            }
            v.drag = Some((pan, point));
            capture = Some(true);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            if v.drag.is_none_or(|(pan, _)| pan != (msg == WM_MBUTTONUP)) {
                return LRESULT(0);
            }
            v.drag = None;
            capture = Some(false);
        }
        WM_MOUSEMOVE => {
            let Some((pan, last)) = v.drag else {
                return LRESULT(0);
            };
            if pan {
                for i in 0..2 {
                    v.pan[i] = v.pan[i]
                        .saturating_add(point[i] - last[i])
                        .clamp(-1_000_000, 1_000_000);
                }
            } else {
                v.split = if v.horizontal {
                    point[1] as f64 / r.bottom.max(1) as f64
                } else {
                    point[0] as f64 / r.right.max(1) as f64
                };
                v.split = v.split.clamp(0., 1.);
            }
            v.drag = Some((pan, point));
        }
        WM_MOUSEWHEEL => {
            let steps = (w.0 >> 16) as i16 as f64 / 120.;
            v.zoom = (v.zoom * 1.25f64.powf(steps)).clamp(0.05, 32.);
        }
        _ => return LRESULT(0),
    }
    let title = retitle.then(|| v.title());
    drop(slot);
    match capture {
        Some(true) => {
            SetCapture(h);
            if GetCapture() != h {
                if let Some(view) = route.view.borrow_mut().as_mut() {
                    view.drag = None;
                }
            }
        }
        Some(false) if GetCapture() == h => {
            let _ = ReleaseCapture();
        }
        _ => {}
    }
    if let Some(title) = title {
        let _ = SetWindowTextW(h, &HSTRING::from(title));
    }
    let _ = InvalidateRect(Some(h), None, false);
    LRESULT(0)
}
