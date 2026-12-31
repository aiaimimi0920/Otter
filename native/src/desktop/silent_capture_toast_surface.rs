//! DPI placement and premultiplied offscreen surface for the silent capture card.
use super::{paint::DrawSpec, Action, Tone, TOAST};
use crate::software_dib::Bitmap;
use windows::core::Result;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    GdiFlush, GetMonitorInfoW, MonitorFromPoint, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
    HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, UpdateLayeredWindow, SM_CXSCREEN, SM_CYSCREEN, ULW_ALPHA,
};

pub(super) struct Surface {
    // Release the render target before the DC it is bound to.
    target: ID2D1DCRenderTarget,
    bitmap: Bitmap,
    size: SIZE,
    dpi: u32,
    action: RECT,
    painted: Option<neuro_mini_ui::theme::Graphite>,
}

fn monitor(anchor: POINT) -> HMONITOR {
    unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) }
}

unsafe fn bounds(anchor: POINT, dpi: u32) -> (POINT, SIZE) {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if GetMonitorInfoW(monitor(anchor), &mut info).as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(1),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(1),
        }
    };
    let scale = |dip: i32| (dip * dpi as i32 + 48) / 96;
    let (w, h, m) = (scale(336), scale(54), scale(16));
    let w = w.min((work.right - work.left - 2 * m).max(1));
    let h = h.min((work.bottom - work.top - 2 * m).max(1));
    let (x, y) = super::super::quick_access_dock::toast_position(work, dpi, w, h, m);
    (POINT { x, y }, SIZE { cx: w, cy: h })
}

impl Surface {
    pub(super) fn matches_theme(&self) -> bool {
        self.painted == Some(crate::desktop::strip_theme::current())
    }

    #[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
    pub(super) fn check_panel(&self, name: &str) {
        use crate::desktop::strip_theme::samples;
        let pixels = self.bitmap.pixels();
        let width = self.size.cx as usize;
        let x = (5 * self.dpi / 96) as usize;
        samples::check_panel_pixel(name, pixels[width * (self.size.cy as usize / 2) + x]);
        samples::save_pixels(name, self.bitmap.size, &pixels);
    }

    unsafe fn allocate(size: SIZE, dpi: u32) -> Result<Self> {
        let bitmap = Bitmap::new(D2D_SIZE_U {
            width: size.cx as u32,
            height: size.cy as u32,
        })?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        })?;
        target.BindDC(
            bitmap.dc(),
            &RECT {
                right: size.cx,
                bottom: size.cy,
                ..Default::default()
            },
        )?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        Ok(Self {
            bitmap,
            target,
            size,
            dpi,
            action: RECT::default(),
            painted: None,
        })
    }

    unsafe fn repaint(&mut self, spec: &super::paint::DrawSpec<'_>) -> Result<()> {
        self.action = super::paint::draw(&self.target, self.size, self.dpi, spec)?;
        GdiFlush().ok()?;
        self.painted = Some(crate::desktop::strip_theme::current());
        Ok(())
    }

    unsafe fn submit(&self, hwnd: HWND, pos: POINT, alpha: u8) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&pos),
            Some(&self.size),
            Some(self.bitmap.dc()),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
    }
}

unsafe fn present(
    hwnd: HWND,
    anchor: POINT,
    spec: &super::paint::DrawSpec<'_>,
    cached: &mut Option<Surface>,
) -> Result<RECT> {
    let mut dpi = GetDpiForWindow(hwnd).clamp(96, 768);
    for pass in 0..2 {
        let (pos, size) = bounds(anchor, dpi);
        // Reuse the DIB and D2D render target across 30 Hz loading ticks and fade-out ticks.
        if !cached
            .as_ref()
            .is_some_and(|s| s.dpi == dpi && (s.size.cx, s.size.cy) == (size.cx, size.cy))
        {
            *cached = Some(Surface::allocate(size, dpi)?);
        }
        let surface = cached.as_mut().expect("offscreen surface");
        if !surface.matches_theme() || spec.tone == Tone::Loading {
            surface.repaint(spec)?;
        }
        surface.submit(hwnd, pos, spec.alpha)?;
        let next_dpi = GetDpiForWindow(hwnd).clamp(96, 768);
        if next_dpi == dpi || pass == 1 {
            return Ok(surface.action);
        }
        dpi = next_dpi;
    }
    unreachable!()
}

fn action_label(action: &Action) -> Option<&'static str> {
    match action {
        Action::None => None,
        Action::ToPin => Some(crate::ui_text::text("toast-action-to-pin")),
        Action::Locate(_) => Some(crate::ui_text::text("toast-action-locate")),
        Action::LocateExport(_) => Some(crate::ui_text::text("toast-open-folder")),
        Action::LoomSettings => Some(crate::ui_text::text("toast-loom-settings")),
    }
}

pub(super) unsafe fn paint_current(hwnd: HWND) -> Result<()> {
    let ticket = super::super::silent_capture_job::Ticket::get();
    // UpdateLayeredWindow can deliver position messages synchronously.
    // Keep ownership of the cached DIB locally and release the RefCell first.
    let (
        tone,
        accent,
        title,
        subtitle,
        action_label,
        hover_button,
        alpha,
        phase,
        anchor,
        mut cached,
    ) = TOAST.with_borrow_mut(|c| {
        let cached = c.cached.take();
        (
            c.tone,
            c.accent,
            c.title.clone(),
            c.subtitle.clone(),
            action_label(&c.action),
            c.hover_button,
            c.alpha,
            c.phase(),
            c.anchor,
            cached,
        )
    });
    let spec = DrawSpec {
        tone,
        accent,
        title: &title,
        subtitle: &subtitle,
        action_label,
        hover_button,
        alpha,
        phase,
    };
    let rect = present(hwnd, anchor, &spec, &mut cached)?;
    TOAST.with_borrow_mut(|c| {
        if c.hwnd == hwnd && ticket.current() {
            c.action_rect = rect;
            c.cached = cached;
        }
    });
    Ok(())
}
