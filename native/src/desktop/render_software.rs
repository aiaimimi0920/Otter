//! Canvas software adapter: generate only offscreen frames; the paint owner submits to windows after releasing model borrows.
use crate::desktop::software_surface::{SoftwareSurface, Submission};
use windows::{
    core::Result,
    Win32::Graphics::Direct2D::{Common::D2D_SIZE_U, *},
};

pub struct Software {
    pub(in crate::desktop) preview_accent: crate::desktop::pin_border_style::Accent,
    surface: SoftwareSurface,
    pending: Option<Submission>,
    opacity: f32,
    pinned: bool,
}
impl Software {
    pub(in crate::desktop) fn ruler_frame(
        &self,
        strip: crate::desktop::ruler_surface::Strip,
    ) -> Result<crate::desktop::ruler_surface::Flat> {
        self.surface.ruler_frame(strip)
    }
    #[cfg(test)]
    pub(in crate::desktop) fn readback_for_test(
        &self,
    ) -> crate::desktop::presentation_readback_test::Pixels {
        assert!(self.pending.is_none());
        self.surface.readback_for_test()
    }
    pub fn new(
        factory: &ID2D1Factory,
        size: D2D_SIZE_U,
        pinned: bool,
        padding: u32,
    ) -> Result<Self> {
        Ok(Self {
            preview_accent: Default::default(),
            surface: if padding == 0 {
                SoftwareSurface::new(factory, size)?
            } else {
                SoftwareSurface::with_padding(factory, size, padding)?
            },
            pending: None,
            opacity: 1.0,
            pinned,
        })
    }
    pub fn set_opacity(&mut self, opacity: f32) -> Result<()> {
        super::super::software_surface::validate_presentation(self.pinned, opacity)?;
        self.opacity = opacity;
        Ok(())
    }
    pub fn resource_target(&self) -> &ID2D1RenderTarget {
        self.surface.resource_target()
    }
    pub fn resize(&mut self, size: D2D_SIZE_U) -> Result<()> {
        self.surface.resize(size)
    }
    pub(in crate::desktop) fn set_preview_padding(
        &mut self,
        size: D2D_SIZE_U,
        padding: u32,
    ) -> Result<()> {
        self.surface.set_preview_padding(size, padding)
    }
    pub fn draw(&mut self, paint: impl FnOnce(&ID2D1RenderTarget) -> Result<()>) -> Result<bool> {
        self.pending = None; // Cancel any unclaimed old frame; never resubmit old pixels.
        self.surface.draw(paint)?;
        self.pending = Some(self.surface.prepare_accented(
            self.pinned,
            self.opacity,
            self.preview_accent,
        )?);
        Ok(false) // Offscreen success does not mean the HWND has presented.
    }
    pub fn take_submission(&mut self) -> Option<Submission> {
        self.pending.take()
    }
}
