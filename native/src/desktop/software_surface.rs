//! Software D2D -> GDI DIB -> HWND/layered window; create no D3D/DXGI/DirectComposition presentation resources.
use crate::software_dib as bitmap;
#[path = "software_submission.rs"]
mod submission;
use std::rc::Rc;
pub(super) use submission::validate as validate_presentation;
pub use submission::Submission;
#[path = "software_window_style.rs"]
pub mod window_style;
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, HWND, RECT};
#[cfg(test)]
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::GdiFlush;

pub struct SoftwareSurface {
    // Destroy target before its bound DC/DIB.
    target: ID2D1DCRenderTarget,
    bitmap: Rc<bitmap::Bitmap>,
    // The DIB includes the optional outer ring; D2D and the ruler see only its center.
    padding: u32,
    // Do not guess binding state after BindDC failure; retain both DCs until target releases, preventing dangling references.
    _failed_bitmap: Option<Rc<bitmap::Bitmap>>,
    // Reserve internal bitmaps for twice the historical maximum pixels; shrinking does not assume D2D released caches. Object/driver overhead still needs measurement.
    scratch: crate::byte_budget::Lease,
    ready: bool,
    failed: bool,
}
impl SoftwareSurface {
    fn content_size(&self) -> D2D_SIZE_U {
        D2D_SIZE_U {
            width: self.bitmap.size.width - 2 * self.padding,
            height: self.bitmap.size.height - 2 * self.padding,
        }
    }

    pub(in crate::desktop) fn ruler_frame(
        &self,
        strip: super::ruler_surface::Strip,
    ) -> Result<super::ruler_surface::Flat> {
        let size = self.content_size();
        if !strip.fits(size.width, size.height) {
            return Err(E_INVALIDARG.into());
        }
        super::ruler_surface::Flat::copy([strip.w, strip.h], |out| {
            self.bitmap
                .copy_rect(strip.x + self.padding, strip.y + self.padding, strip.w, out)
        })
    }
    #[cfg(test)]
    pub(in crate::desktop) fn readback_for_test(
        &self,
    ) -> crate::desktop::presentation_readback_test::Pixels {
        let size = self.content_size();
        assert!(size.width <= 256 && size.height <= 256);
        let length = bitmap::byte_count(size).unwrap();
        let lease = crate::pixels::reserve(length).unwrap();
        let mut bytes = vec![0; length];
        self.bitmap
            .copy_rect(self.padding, self.padding, size.width, &mut bytes)
            .unwrap();
        crate::desktop::presentation_readback_test::Pixels {
            size: [size.width, size.height],
            bytes: crate::pixels::Pixels::from_reserved(bytes, lease),
        }
    }
    pub fn new(factory: &ID2D1Factory, size: D2D_SIZE_U) -> Result<Self> {
        Self::with_padding(factory, size, 0)
    }
    pub(in crate::desktop) fn with_padding(
        factory: &ID2D1Factory,
        size: D2D_SIZE_U,
        padding: u32,
    ) -> Result<Self> {
        let bitmap = Rc::new(bitmap::Bitmap::padded(size, padding)?);
        let scratch = crate::pixels::reserve(bitmap::byte_count(size)? * 2)
            .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Software scratch pixel budget exhausted"))?;
        unsafe {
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
            target.BindDC(bitmap.dc(), &rect(size, padding))?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self {
                target,
                bitmap,
                padding,
                _failed_bitmap: None,
                scratch,
                ready: false,
                failed: false,
            })
        }
    }
    // Only internal Canvas synchronous-resource adaptation; never retain target or start frames outside draw.
    pub(in crate::desktop) fn resource_target(&self) -> &ID2D1RenderTarget {
        &self.target
    }
    pub fn resize(&mut self, size: D2D_SIZE_U) -> Result<()> {
        self.resize_with_padding(size, self.padding)
    }
    pub(in crate::desktop) fn set_preview_padding(
        &mut self,
        size: D2D_SIZE_U,
        padding: u32,
    ) -> Result<()> {
        if padding != self.padding {
            self.resize_with_padding(size, padding)?;
        }
        Ok(())
    }
    fn resize_with_padding(&mut self, size: D2D_SIZE_U, padding: u32) -> Result<()> {
        if self.failed {
            return Err(Error::new(E_FAIL, "Software surface requires rebuild"));
        }
        if size == self.content_size() && padding == self.padding {
            return Ok(());
        }
        self.ready = false;
        let next = Rc::new(bitmap::Bitmap::padded(size, padding)?);
        if !self.scratch.grow_to(bitmap::byte_count(size)? * 2) {
            return Err(Error::new(
                E_OUTOFMEMORY,
                "Software scratch growth exceeds pixel budget",
            ));
        }
        if let Err(error) = unsafe { self.target.BindDC(next.dc(), &rect(size, padding)) } {
            self.failed = true;
            self._failed_bitmap = Some(next);
            return Err(error);
        }
        self.bitmap = next;
        self.padding = padding;
        Ok(())
    }
    /// Trusted internal drawing adapter: closures must neither retain/clone target outside the scope nor call BeginDraw/EndDraw themselves.
    /// Lease protection covers this owner's drawing entry, not arbitrary unsafe COM operations bypassing the interface.
    pub fn draw(&mut self, paint: impl FnOnce(&ID2D1RenderTarget) -> Result<()>) -> Result<()> {
        self.ready = false;
        if self.failed {
            return Err(Error::new(E_FAIL, "Software surface requires rebuild"));
        }
        // If an unsubmitted frame owns the same DIB, later drawing cannot overwrite its pixels; cancellation/submission restores access automatically.
        if Rc::strong_count(&self.bitmap) != 1 {
            return Err(Error::new(
                E_FAIL,
                "Software frame is still pending submission",
            ));
        }
        super::render_frame::draw(&self.target, || paint(&self.target))?;
        // EndDraw transfers the internal bitmap to GDI; drain this thread's GDI batch before reading the DIB/submitting the window.
        unsafe {
            GdiFlush().ok()?;
        }
        self.ready = true;
        Ok(())
    }
    /// Callers own HWND styles; this candidate never changes window redirection/layered flags autonomously.
    pub fn present(&mut self, hwnd: HWND, pinned: bool, opacity: f32) -> Result<()> {
        self.prepare_present(pinned, opacity)?.present(hwnd)
    }
    /// Transfer only an immutable pixel lease without HWND API calls; window owners submit after releasing model borrows.
    /// Do not draw into the same DIB until submission/discard; newly resized DIBs remain subject to the shared budget.
    pub fn prepare_present(&mut self, pinned: bool, opacity: f32) -> Result<Submission> {
        self.prepare_accented(pinned, opacity, Default::default())
    }
    pub(super) fn prepare_accented(
        &mut self,
        pinned: bool,
        opacity: f32,
        accent: super::pin_border_style::Accent,
    ) -> Result<Submission> {
        submission::validate(pinned, opacity)?;
        if self.padding != 0 && (!pinned || (opacity * 255.0).round() != 255.0) {
            return Err(Error::new(
                E_INVALIDARG,
                "Padded DIB requires opaque pin presentation",
            ));
        }
        if !std::mem::take(&mut self.ready) {
            return Err(Error::new(
                E_FAIL,
                "Software present requires completed draw",
            ));
        }
        if self.padding != 0 {
            // EndDraw and GdiFlush succeeded; seal the ring before sharing the DIB.
            Rc::get_mut(&mut self.bitmap)
                .ok_or_else(|| Error::new(E_FAIL, "Preview DIB is still shared"))?
                .accent_border(
                    self.padding,
                    super::pin_border_style::alpha(opacity),
                    accent,
                );
        }
        let mut submission =
            Submission::new(Rc::clone(&self.bitmap), pinned, opacity, self.padding);
        submission.accent = accent;
        Ok(submission)
    }
}
fn rect(size: D2D_SIZE_U, padding: u32) -> RECT {
    RECT {
        left: padding as i32,
        top: padding as i32,
        right: (padding + size.width) as i32,
        bottom: (padding + size.height) as i32,
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "software_surface_tests.rs"]
mod tests;
