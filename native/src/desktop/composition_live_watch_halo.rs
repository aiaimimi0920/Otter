//! An owned, capture-excluded popup. Only the margin around the host has coverage.
use super::*;
use crate::desktop::{
    composition::live::chrome::{breathing_metrics, BreathingMetrics},
    crop_input::Dib,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;

const CLASS: windows::core::PCWSTR = w!("Otter.Native.LiveWatchHalo");
// Live's 16 MP limit plus up to 144 px of padding on each side.
const MAX_BYTES: usize = 80 * 1024 * 1024;

pub(super) struct Halo {
    pub(super) hwnd: HWND,
    host: HWND,
    dib: Dib,
    last: Option<(RECT, u32, (Trigger, u16))>,
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn topmost(hwnd: HWND) -> WINDOW_EX_STYLE {
    WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST
}

impl Halo {
    unsafe fn new(host: HWND) -> Result<Self> {
        static CLASS_READY: OnceLock<std::result::Result<(), HRESULT>> = OnceLock::new();
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        CLASS_READY
            .get_or_init(|| {
                if RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: CLASS,
                    lpfnWndProc: Some(procedure),
                    ..Default::default()
                }) == 0
                {
                    Err(Error::from_win32().code())
                } else {
                    Ok(())
                }
            })
            .map_err(Error::from_hresult)?;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | topmost(host),
            CLASS,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(host),
            None,
            Some(instance),
            None,
        )?;
        let layer = Self {
            hwnd,
            host,
            dib: Dib::default(),
            last: None,
        };
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        Ok(layer)
    }

    pub(super) unsafe fn update(
        slot: &mut Option<Self>,
        host: HWND,
        state: &State,
        alert: (Trigger, u16),
    ) -> Result<()> {
        let mut rect = RECT::default();
        GetWindowRect(host, &mut rect)?;
        let dpi = GetDpiForWindow(host).max(96);
        let width = rect.right.saturating_sub(rect.left).max(0) as u32;
        let height = rect.bottom.saturating_sub(rect.top).max(0) as u32;
        crate::desktop::composition::validate_size(D2D_SIZE_U { width, height })?;
        if slot.as_ref().is_some_and(|h| {
            GetWindow(h.hwnd, GW_OWNER).ok() != Some(host) || topmost(h.hwnd) != topmost(host)
        }) {
            drop(slot.take());
        }
        if slot.is_none() {
            if state.visible_alert(host).is_none() {
                return Ok(());
            }
            *slot = Some(Self::new(host)?);
        }
        let layer = slot.as_mut().unwrap();
        let key = (rect, dpi, alert);
        if layer.last != Some(key) {
            let metrics = breathing_metrics(alert.1, dpi);
            let pad = metrics.pad_px as i32;
            let size = (width + 2 * pad as u32, height + 2 * pad as u32);
            let reset = layer.last.is_none_or(|(old, scale, _)| {
                scale != dpi
                    || old.right - old.left != width as i32
                    || old.bottom - old.top != height as i32
            });
            GdiFlush().ok()?;
            let dc = layer
                .dib
                .paint_custom(size, MAX_BYTES, |bytes, stride| {
                    let pixels = bytes.as_chunks_mut::<4>().0;
                    rasterize(pixels, stride / 4, size, alert.0, &metrics, reset);
                })
                .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Live halo DIB unavailable"))?;
            UpdateLayeredWindow(
                layer.hwnd,
                None,
                Some(&POINT {
                    x: rect.left.saturating_sub(pad),
                    y: rect.top.saturating_sub(pad),
                }),
                Some(&SIZE {
                    cx: size.0 as i32,
                    cy: size.1 as i32,
                }),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                ULW_ALPHA,
            )?;
            layer.last = Some(key);
        }
        // Keep the popup immediately above its owner, not above unrelated applications.
        let above = GetWindow(host, GW_HWNDPREV).unwrap_or(HWND_TOP);
        if (above != layer.hwnd || !IsWindowVisible(layer.hwnd).as_bool())
            && state.visible_alert(host).is_some()
        {
            let mut flags =
                SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE;
            if above == layer.hwnd {
                flags |= SWP_NOZORDER;
            }
            SetWindowPos(layer.hwnd, Some(above), 0, 0, 0, 0, flags)?;
        }
        Ok(())
    }
}

impl Drop for Halo {
    fn drop(&mut self) {
        unsafe {
            if GetWindow(self.hwnd, GW_OWNER).ok() == Some(self.host) {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn sample_color([red, green, blue]: [u8; 3], d: f32, metrics: &BreathingMetrics) -> [u8; 4] {
    if metrics.strength <= 0.0 || d >= metrics.spread_px {
        return [0; 4];
    }
    let rim = ((metrics.rim_px + 0.5 - d) / 1.1).clamp(0.0, 1.0);
    let rim_s = rim * rim * (3.0 - 2.0 * rim);
    let t =
        ((metrics.spread_px - d) / (metrics.spread_px - metrics.rim_px).max(1.0)).clamp(0.0, 1.0);
    let aura = t * t * (0.65 + 0.35 * t);
    let alpha = (metrics.strength * (234.0 * rim_s + 118.0 * (1.0 - rim_s) * aura))
        .round()
        .clamp(0.0, 255.0) as u8;
    let premul = |v: u8| (f32::from(v) * f32::from(alpha) / 255.0).round() as u8;
    [premul(blue), premul(green), premul(red), alpha]
}

// Partitioned premultiplied BGRA radial halo (1D straight bands + 4 Euclidean rounded
// corner quadrants). Never walks the host interior on animation ticks.
pub(super) fn rasterize(
    pixels: &mut [[u8; 4]],
    stride: usize,
    size: (u32, u32),
    rule: Trigger,
    metrics: &BreathingMetrics,
    reset: bool,
) {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let pad = metrics.pad_px.min(w / 2).min(h / 2);
    if reset {
        for y in pad..h - pad {
            pixels[y * stride + pad..y * stride + w - pad].fill([0; 4]);
        }
    }
    let rgb = rule.rgb();
    let ring: Vec<[u8; 4]> = (0..pad)
        .map(|i| sample_color(rgb, (pad - i) as f32 - 0.5, metrics))
        .collect();
    let rev_ring: Vec<[u8; 4]> = ring.iter().copied().rev().collect();
    for (i, &c) in ring.iter().enumerate() {
        pixels[i * stride + pad..i * stride + w - pad].fill(c);
        pixels[(h - 1 - i) * stride + pad..(h - 1 - i) * stride + w - pad].fill(c);
    }
    for y in pad..h - pad {
        let row = y * stride;
        pixels[row..row + pad].copy_from_slice(&ring);
        pixels[row + w - pad..row + w].copy_from_slice(&rev_ring);
    }
    for cy in 0..pad {
        let dy = pad as f32 - (cy as f32 + 0.5);
        let top = cy * stride;
        let bot = (h - 1 - cy) * stride;
        for cx in 0..pad {
            let dx = pad as f32 - (cx as f32 + 0.5);
            let c = sample_color(rgb, dx.hypot(dy), metrics);
            let rx = w - 1 - cx;
            pixels[top + cx] = c;
            pixels[top + rx] = c;
            pixels[bot + cx] = c;
            pixels[bot + rx] = c;
        }
    }
}
