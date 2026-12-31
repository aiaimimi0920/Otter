//! Clean transparent rounded window capture: isolated WGC / PrintWindow acquisition, Win11 DWM
//! rounded-corner AA alpha cutout, and optional transparent soft drop-shadow wrapping.
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    capture_color::SdrFrame,
    capture_dynamic::{Backend, Frame, Outcome},
    desktop::{
        capture_windows::Candidate,
        export::source_resolution::beautify::{Header, Settings as BeautifySettings},
        image::Image,
    },
    viewport::checked_image_bytes,
};
use otter_core::{beautify_layout::Ratio, window_corner_mask::apply_rounded_corner_alpha};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

pub(in crate::desktop) const SHADOW_PADDING: i32 = 28;

pub(in crate::desktop) fn resolve_selection(
    prefs: otter_core::wave2_prefs::WindowCapturePrefs,
    has_mask: bool,
    target: Option<WindowCaptureTarget>,
    screen: RECT,
) -> (Option<WindowCaptureTarget>, RECT) {
    let clean = (prefs.mode == otter_core::wave2_prefs::WindowCaptureMode::Clean && !has_mask)
        .then_some(target)
        .flatten();
    (clean, screen)
}

pub(in crate::desktop) fn pin_origin(screen: RECT, clean: bool, soft_shadow: bool) -> POINT {
    if clean && soft_shadow {
        POINT {
            x: screen.left.saturating_sub(SHADOW_PADDING),
            y: screen.top.saturating_sub(SHADOW_PADDING),
        }
    } else {
        POINT {
            x: screen.left,
            y: screen.top,
        }
    }
}

pub(in crate::desktop) fn checked_preview(
    frame: Frame,
    screen: RECT,
    clean: bool,
) -> Result<SdrFrame, ()> {
    if !clean {
        return frame.into_checked_preview(screen).map_err(|_| ());
    }
    let (sdr, _) = frame.into_parts();
    (checked_image_bytes(sdr.width, sdr.height) == Some(sdr.pixels.len()))
        .then_some(sdr)
        .ok_or(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) struct WindowCaptureTarget {
    pub hwnd: usize,
    pub pid: u32,
    pub rect: RECT,
    selection: RECT,
}

fn is_shell_or_own_window(hwnd: HWND, pid: u32) -> bool {
    unsafe {
        if hwnd.0.is_null()
            || hwnd == GetShellWindow()
            || hwnd == GetDesktopWindow()
            || pid == GetCurrentProcessId()
        {
            return true;
        }
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf) as usize;
        let class = String::from_utf16_lossy(&buf[..len]);
        matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "SHELLDLL_DefView"
                | "SysListView32"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "DV2ControlHost"
                | "Tooltip"
                | "ToolTips_Class32"
        )
    }
}

/// Match an exact snapped top-level window candidate for clean transparent window capture,
/// intersecting candidate bounds with `virtual_screen` so monitor-edge windows still resolve.
pub(in crate::desktop) fn resolve_candidate(
    candidates: &[Candidate],
    virtual_screen: RECT,
    screen: RECT,
) -> Option<WindowCaptureTarget> {
    // The first matching rectangle owns the selection, even if that HWND
    // subsequently disappears. Never silently select the window behind it.
    let &(rect, raw, pid) = candidates.iter().find(|&&(rect, _, _)| {
        let clipped = RECT {
            left: rect.left.max(virtual_screen.left),
            top: rect.top.max(virtual_screen.top),
            right: rect.right.min(virtual_screen.right),
            bottom: rect.bottom.min(virtual_screen.bottom),
        };
        clipped == screen
    })?;
    (!is_shell_or_own_window(HWND(raw as *mut _), pid)).then_some(WindowCaptureTarget {
        hwnd: raw,
        pid,
        rect,
        selection: screen,
    })
}

unsafe fn corner_radius_px(hwnd: HWND) -> f32 {
    if IsZoomed(hwnd).as_bool() {
        return 0.0;
    }
    let dpi = GetDpiForWindow(hwnd).max(96) as f32;
    let mut pref = 0u32;
    let has_pref = DwmGetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&mut pref as *mut u32).cast(),
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok();
    let dip = if has_pref {
        match pref {
            1 => 0.0, // DWMWCP_DONOTROUND
            2 => 8.0, // DWMWCP_ROUND
            3 => 4.0, // DWMWCP_ROUNDSMALL
            _ => default_win11_corner_dip(hwnd),
        }
    } else {
        default_win11_corner_dip(hwnd)
    };
    dip * (dpi / 96.0)
}

unsafe fn default_win11_corner_dip(hwnd: HWND) -> f32 {
    let win11 = otter_media::capture_platform::query().is_ok_and(|info| info.windows_11_or_newer());
    if !win11 {
        return 0.0;
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let framed = (style & (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_BORDER.0)) != 0;
    if framed {
        8.0
    } else {
        0.0
    }
}

unsafe fn capture_via_print_window(
    hwnd: HWND,
    expected: RECT,
    cancel: &AtomicBool,
) -> Option<SdrFrame> {
    let mut wr = RECT::default();
    GetWindowRect(hwnd, &mut wr).ok()?;
    let (ww, wh) = (
        wr.right.checked_sub(wr.left)?,
        wr.bottom.checked_sub(wr.top)?,
    );
    if ww <= 0
        || wh <= 0
        || expected.left < wr.left
        || expected.top < wr.top
        || expected.right > wr.right
        || expected.bottom > wr.bottom
        || cancel.load(Ordering::Acquire)
    {
        return None;
    }
    let dib_bytes = checked_image_bytes(ww as u32, wh as u32)?;
    let _dib_lease = crate::pixels::reserve(dib_bytes)?;
    let (cw, ch) = (
        expected.right.abs_diff(expected.left),
        expected.bottom.abs_diff(expected.top),
    );
    let len = checked_image_bytes(cw, ch)?;
    let mut lease = crate::pixels::reserve(len)?;
    let mut dst = Vec::new();
    dst.try_reserve_exact(len).ok()?;
    if !lease.grow_to(dst.capacity()) {
        return None;
    }
    let screen_dc = GetDC(None);
    if screen_dc.is_invalid() {
        return None;
    }
    let mem_dc = CreateCompatibleDC(Some(screen_dc));
    if mem_dc.is_invalid() {
        let _ = ReleaseDC(None, screen_dc);
        return None;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ww,
            biHeight: -wh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let dib = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
    let mut out = None;
    if let Some(dib) = dib {
        let old = SelectObject(mem_dc, HGDIOBJ(dib.0));
        // PW_RENDERFULLCONTENT = 2
        if !old.is_invalid()
            && !bits.is_null()
            && !cancel.load(Ordering::Acquire)
            && PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(2)).as_bool()
            && GdiFlush().as_bool()
        {
            let left = (expected.left - wr.left) as usize;
            let top = (expected.top - wr.top) as usize;
            let src = std::slice::from_raw_parts(bits.cast::<u8>(), dib_bytes);
            let mut non_black = false;
            for y in 0..ch as usize {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                let start = ((top + y) * ww as usize + left) * 4;
                let offset = dst.len();
                dst.extend_from_slice(&src[start..start + cw as usize * 4]);
                for pixel in dst[offset..].chunks_exact_mut(4) {
                    non_black |= pixel[..3] != [0, 0, 0];
                    pixel[3] = 255;
                }
            }
            if non_black && dst.len() == len {
                out = Some(SdrFrame {
                    width: cw,
                    height: ch,
                    pixels: crate::pixels::Pixels::from_reserved(dst, lease),
                });
            }
        }
        if !old.is_invalid() {
            SelectObject(mem_dc, old);
        }
        let _ = DeleteObject(HGDIOBJ(dib.0));
    }
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(None, screen_dc);
    out
}

fn wrap_soft_shadow(frame: SdrFrame, radius: f32, cancel: &AtomicBool) -> Result<SdrFrame, String> {
    let inner = Image {
        width: frame.width,
        height: frame.height,
        pixels: frame.pixels,
    };
    let settings = BeautifySettings {
        ratio: Ratio::Auto,
        header: Header::None,
        transparent: true,
        adaptive: false,
        auto_balance: false,
        strength: 0.38,
        padding: SHADOW_PADDING as u32,
        radius: f64::from(radius),
        shadow: true,
        shadow_sigma: 14.0,
        shadow_offset: 8,
        colors: ([0, 0, 0], [0, 0, 0]),
    };
    let wrapped =
        super::export::source_resolution::beautify::compose_scaled(&inner, &settings, 1.0, cancel)
            .map_err(|e| e.to_string())?;
    Ok(SdrFrame {
        width: wrapped.width,
        height: wrapped.height,
        pixels: wrapped.pixels,
    })
}

impl WindowCaptureTarget {
    fn check(self, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Window capture cancelled".into());
        }
        let hwnd = HWND(self.hwnd as *mut _);
        let mut pid = 0;
        unsafe {
            if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0
                || pid == 0
                || pid != self.pid
                || super::capture_windows::eligible_bounds(hwnd) != Some(self.rect)
            {
                return Err("Selected window changed during capture".into());
            }
        }
        Ok(())
    }

    fn crop(self, frame: SdrFrame) -> Result<SdrFrame, String> {
        if self.rect.right.checked_sub(self.rect.left) != i32::try_from(frame.width).ok()
            || self.rect.bottom.checked_sub(self.rect.top) != i32::try_from(frame.height).ok()
            || checked_image_bytes(frame.width, frame.height) != Some(frame.pixels.len())
        {
            return Err("Selected window dimensions changed".into());
        }
        if self.rect == self.selection {
            return Ok(frame);
        }
        let rect = RECT {
            left: self.selection.left - self.rect.left,
            top: self.selection.top - self.rect.top,
            right: self.selection.right - self.rect.left,
            bottom: self.selection.bottom - self.rect.top,
        };
        let image = Image {
            width: frame.width,
            height: frame.height,
            pixels: frame.pixels,
        };
        let cropped = super::capture_crop::crop(&image, rect).map_err(|e| e.to_string())?;
        Ok(SdrFrame {
            width: cropped.width,
            height: cropped.height,
            pixels: cropped.pixels,
        })
    }
}

/// A failed isolated capture must never publish the desktop underneath the target.
fn isolated_frame(
    result: Result<SdrFrame, otter_runtime::capture_wgc::Error>,
    fallback: impl FnOnce() -> Option<SdrFrame>,
) -> Result<(SdrFrame, Backend), String> {
    use otter_runtime::capture_wgc::Error;
    match result {
        Ok(frame) => Ok((frame, Backend::Wgc)),
        Err(Error::Unsupported | Error::Api(_) | Error::Timeout) => fallback()
            .map(|frame| (frame, Backend::Gdi))
            .ok_or_else(|| "Isolated window capture failed".into()),
        Err(error) => Err(format!("Window capture failed: {error:?}")),
    }
}

pub(in crate::desktop) fn capture(
    target: WindowCaptureTarget,
    soft_shadow: bool,
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    let hwnd = HWND(target.hwnd as *mut _);
    target.check(cancel)?;
    let radius = unsafe { corner_radius_px(hwnd) };
    let (mut sdr, backend) = isolated_frame(
        otter_runtime::capture_wgc::window_pbgra(hwnd, cancel),
        || {
            target.check(cancel).ok()?;
            unsafe { capture_via_print_window(hwnd, target.rect, cancel) }
        },
    )?;
    target.check(cancel)?;
    // Whole-window shadow composition applies its own antialiased mask. Crops
    // must instead retain the original window's corners, not round the cut edges.
    let round_in_shadow = soft_shadow && target.rect == target.selection;
    if radius > 0.0 && !round_in_shadow {
        let buf = sdr
            .pixels
            .as_mut_unique()
            .ok_or("Window frame is not unique")?;
        if !apply_rounded_corner_alpha(buf, sdr.width, sdr.height, radius) {
            return Err("Invalid window alpha mask".into());
        }
    }
    let mut sdr = target.crop(sdr)?;
    if soft_shadow {
        sdr = wrap_soft_shadow(sdr, if round_in_shadow { radius } else { 0. }, cancel)?;
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Window capture cancelled".into());
    }
    Ok(Outcome {
        downgraded: matches!(backend, Backend::Gdi),
        backend,
        frame: Frame::Sdr(sdr),
        reason: None,
        display: None,
        diagnostic: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_capture_never_retries_cancel_budget_or_changed_frames() {
        use otter_runtime::capture_wgc::Error;
        for error in [
            Error::Cancelled,
            Error::Budget,
            Error::Dimensions,
            Error::Resized,
        ] {
            assert!(isolated_frame(Err(error), || panic!("unexpected PrintWindow")).is_err());
        }
        assert!(isolated_frame(Err(Error::Unsupported), || None).is_err());
    }

    #[test]
    fn clean_window_selection_preserves_z_order_and_crops_offscreen_pixels() {
        let rect = RECT {
            left: -1,
            top: 0,
            right: 1,
            bottom: 1,
        };
        let selection = RECT { left: 0, ..rect };
        let own = unsafe { GetCurrentProcessId() };
        let candidates = [(rect, 1, own), (rect, 2, own + 1)];
        assert!(resolve_candidate(&candidates, selection, selection).is_none());
        let target = WindowCaptureTarget {
            hwnd: 0,
            pid: 0,
            rect,
            selection,
        };
        assert!(target.check(&AtomicBool::new(false)).is_err());
        let pixels = crate::pixels::Pixels::from_reserved(
            vec![1, 2, 3, 255, 4, 5, 6, 255],
            crate::pixels::reserve(8).unwrap(),
        );
        let cropped = target
            .crop(SdrFrame {
                width: 2,
                height: 1,
                pixels,
            })
            .unwrap();
        assert_eq!((cropped.width, cropped.height), (1, 1));
        assert_eq!(&*cropped.pixels, &[4, 5, 6, 255]);
    }
}
