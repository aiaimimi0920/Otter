//! Immutable software frames on the UI thread: own DIB/pixel budgets without borrowing Canvas, D2D targets, or window state.
use super::bitmap::Bitmap;
use std::rc::Rc;
use windows::core::{Error, Result};
use windows::Win32::Foundation::{COLORREF, E_FAIL, E_INVALIDARG, HWND, POINT, SIZE};
#[cfg(test)]
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, RECT, WPARAM};
#[cfg(test)]
use windows::Win32::Graphics::Gdi::GetPixel;
use windows::Win32::Graphics::Gdi::{
    BitBlt, GdiFlush, GetDC, ReleaseDC, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, HDC,
    NOMIRRORBITMAP, SRCCOPY,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowRect, IsWindowVisible, RegisterClassW,
    UnregisterClassW, WM_STYLECHANGING, WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, UpdateLayeredWindow, GWL_EXSTYLE,
    ULW_ALPHA, WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP,
};

/// A single-consumption submission credential. Rc confines it to the UI thread and extends DC/DIB lifetime; no pixel copies or background queue.
pub struct Submission {
    pub(super) accent: crate::desktop::pin_border_style::Accent,
    bitmap: Rc<Bitmap>,
    pinned: bool,
    opacity: f32,
    direct_padding: u32,
}
impl Submission {
    #[cfg(test)]
    pub(in crate::desktop) fn directly_framed(&self) -> bool {
        self.direct_padding != 0
    }
    #[cfg(test)]
    pub(in crate::desktop) fn fixture_pixels(&self) -> Vec<[u8; 4]> {
        assert!(self.bitmap.size.width <= 288 && self.bitmap.size.height <= 288);
        self.bitmap.pixels()
    }
    #[cfg(test)]
    pub(in crate::desktop) unsafe fn fixture_pixel(&self, x: i32, y: i32) -> COLORREF {
        GetPixel(self.bitmap.dc(), x, y)
    }
    pub(in crate::desktop) fn prepare_preview(self, padding: u32, border: bool) -> Result<Self> {
        if self.direct_padding != 0 {
            if !border || self.direct_padding != padding {
                return Err(Error::new(E_INVALIDARG, "Preview border geometry changed"));
            }
            return Ok(self);
        }
        if padding == 0 && !border {
            return Ok(self);
        }
        let mut bitmap = self.bitmap.framed(padding, self.opacity, border)?;
        if border && self.accent != crate::desktop::pin_border_style::Accent::Idle {
            bitmap.accent_border(
                padding,
                crate::desktop::pin_border_style::alpha(self.opacity),
                self.accent,
            );
        }
        Ok(Self::new(Rc::new(bitmap), true, 1.0, 0))
    }
    pub(super) fn new(bitmap: Rc<Bitmap>, pinned: bool, opacity: f32, direct_padding: u32) -> Self {
        Self {
            accent: Default::default(),
            bitmap,
            pinned,
            opacity,
            direct_padding,
        }
    }
    /// Callers own the target HWND and call after releasing Canvas/State borrows; confirm presentation counts only on success.
    /// UpdateLayeredWindow may synchronously send size messages; this credential independently retains source pixels during reentrancy.
    /// Success and failure both consume the credential; do not retry or change window styles here.
    pub fn present(self, hwnd: HWND) -> Result<()> {
        self.present_at(hwnd, None)
    }
    pub(in crate::desktop) fn present_at(self, hwnd: HWND, position: Option<POINT>) -> Result<()> {
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool()
                || GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId()
            {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Software submission requires a UI-thread HWND",
                ));
            }
            let style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
            if (!self.pinned && style.contains(WS_EX_NOREDIRECTIONBITMAP))
                || style.contains(WS_EX_LAYERED) != self.pinned
            {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Software HWND style is incompatible",
                ));
            }
            let size = self.bitmap.size;
            if self.pinned {
                // Without a new position, ULW updates in place without reading back window coordinates.
                UpdateLayeredWindow(
                    hwnd,
                    None,
                    position.as_ref().map(std::ptr::from_ref),
                    Some(&SIZE {
                        cx: size.width as i32,
                        cy: size.height as i32,
                    }),
                    Some(self.bitmap.dc()),
                    Some(&POINT::default()),
                    COLORREF(0),
                    Some(&BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: (self.opacity * 255.0).round() as u8,
                        AlphaFormat: AC_SRC_ALPHA as u8,
                    }),
                    ULW_ALPHA,
                )?;
                GdiFlush().ok()
            } else {
                let dc = GetDC(Some(hwnd));
                if dc.is_invalid() {
                    return Err(Error::new(E_FAIL, "Software window DC unavailable"));
                }
                let dc = WindowDc(hwnd, dc);
                let copied = BitBlt(
                    dc.1,
                    0,
                    0,
                    size.width as i32,
                    size.height as i32,
                    Some(self.bitmap.dc()),
                    0,
                    0,
                    SRCCOPY | NOMIRRORBITMAP,
                );
                // Flush only once before releasing the DC/source bitmap, preserving transfer or flush failures.
                let flushed = GdiFlush().ok();
                copied.and(flushed)
            }
        }
    }
}
pub(in crate::desktop) fn validate(pinned: bool, opacity: f32) -> Result<()> {
    if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) || (!pinned && opacity != 1.0) {
        return Err(Error::new(E_INVALIDARG, "Invalid software window opacity"));
    }
    Ok(())
}
struct WindowDc(HWND, HDC);
impl Drop for WindowDc {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseDC(Some(self.0), self.1);
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "software_submission_tests.rs"]
mod tests;
