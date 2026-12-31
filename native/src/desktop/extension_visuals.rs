//! Extension views within original Canvas; prepare declarative Surfaces only, without overlay HWNDs or independent presentation layers.
use super::canvas::Canvas;
use super::{display_frame::Frame, extension_document::Source};
#[cfg(test)]
use crate::extension_visual::Bounds;
use crate::{extension_visual::Visual, surface_presentation::Presentation};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{E_INVALIDARG, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::InvalidateRect;
pub(super) struct Views {
    items: Vec<(Visual, RefCell<Presentation>)>,
    // Only the host can append an input-only OCR projection after these surfaces.
    projected: usize,
    target: Cell<usize>,
    valid: Cell<bool>,
    in_image_translation: Cell<bool>,
    press: RefCell<Option<input::Press>>,
    regions: RefCell<Vec<crate::surface_clip::Rect>>,
    size: Cell<[f32; 2]>,
    language: Cell<crate::ui_text::DisplayLanguage>,
}
#[path = "extension_visual_input.rs"]
mod input;
#[path = "extension_visual_locale.rs"]
mod locale;
pub(super) use input::Outcome;
pub(super) struct Bound {
    source: Source,
    views: Rc<Views>,
}
impl Views {
    pub(super) fn prepare(visuals: Vec<Visual>, unit_size: [f32; 2]) -> Result<Self> {
        let language = crate::ui_text::current_language();
        let mut items = Vec::new();
        for visual in visuals {
            let presentation = locale::prepare(&visual, unit_size, language)?;
            items.push((visual, RefCell::new(presentation)));
        }
        let mut views = Self {
            projected: items.len(),
            items,
            target: Cell::new(0),
            valid: Cell::new(true),
            in_image_translation: Cell::new(false),
            press: RefCell::new(None),
            regions: RefCell::new(Vec::new()),
            size: Cell::new(unit_size),
            language: Cell::new(language),
        };
        *views.regions.get_mut() = views.build_regions();
        Ok(views)
    }
    pub(super) fn retain_ocr_rows(
        &mut self,
        canvas: &Canvas,
        layer: &super::translation_layer::Layer,
    ) -> Result<()> {
        let Some(v) = super::local_ocr_inline::selection_rows(canvas, layer) else {
            return Ok(());
        };
        let p = locale::prepare(&v, self.size.get(), self.language.get())?;
        self.items.push((v, RefCell::new(p)));
        *self.regions.get_mut() = self.build_regions();
        Ok(())
    }
    fn resize(&self, unit_size: [f32; 2]) -> Result<()> {
        let previous = self.size.get();
        if previous == unit_size {
            return Ok(());
        }
        // Reflow any scene whose resolved viewport bounds change with the unit size (including full-unit 8192x8192 overlays).
        let mut changed = false;
        for (v, p) in &self.items {
            let bounds = v.bounds.resolve(unit_size);
            if v.bounds.resolve(previous) != bounds {
                let size = [bounds[2].max(1.), bounds[3].max(1.)];
                let mut p = p.borrow_mut();
                p.reflow(
                    crate::surface_viewport::style(),
                    crate::surface_viewport::context(size),
                    size,
                )?;
                p.embed_controls()?;
                changed = true;
            }
        }
        self.size.set(unit_size);
        if changed {
            *self.regions.borrow_mut() = self.build_regions();
        }
        Ok(())
    }
    pub(super) fn suppress_translation(&self) {
        self.in_image_translation.set(true);
        *self.regions.borrow_mut() = self.build_regions();
    }
    fn suppressed(&self, visual: &Visual) -> bool {
        self.in_image_translation.get() && visual.plugin == crate::extension_visual::TRANSLATE
    }
    pub(super) fn bind(self, canvas: &Canvas, frame: Option<&Frame>) -> Bound {
        Bound {
            source: Source::capture(canvas, frame),
            views: Rc::new(self),
        }
    }
}
impl Bound {
    pub(super) fn is_empty(&self) -> bool {
        self.views.items.is_empty()
    }
    // Pixel tools can ignore local OCR hit targets. A leased clipboard path
    // still requires a genuinely empty view set, even at publication time.
    pub(super) fn is_empty_or_local_ocr(&self) -> bool {
        self.views
            .items
            .iter()
            .all(|(v, _)| v.attachment == "otter.local/ocr.result")
    }
    pub(super) fn all_surfaces_suppressed(&self) -> bool {
        self.views.items[..self.views.projected]
            .iter()
            .all(|(v, _)| self.views.suppressed(v))
    }
    pub(super) fn resize(
        &self,
        canvas: &Canvas,
        frame: Option<&Frame>,
        size: [f32; 2],
    ) -> Result<()> {
        if self.views.valid.get() && self.source.matches(&canvas.editor, frame) {
            self.views.resize(size)?;
        }
        Ok(())
    }
    pub(super) fn shared(&self) -> Rc<Views> {
        self.views.clone()
    }
    pub(super) fn views(&self, canvas: &Canvas, frame: Option<&Frame>) -> Option<Rc<Views>> {
        (self.views.valid.get() && self.source.matches(&canvas.editor, frame))
            .then(|| self.views.clone())
    }
    pub(super) fn rebind(
        &self,
        source: &Canvas,
        copy: &Canvas,
        frame: Option<&Frame>,
    ) -> Option<Self> {
        self.source.matches(&source.editor, frame).then(|| Self {
            source: Source::capture(copy, frame),
            views: self.views.clone(),
        })
    }
    pub(super) fn active(&self, canvas: &Canvas, frame: Option<&Frame>, translation: bool) -> bool {
        let plugin = if translation {
            crate::extension_visual::TRANSLATE
        } else {
            crate::extension_visual::OCR
        };
        self.views.valid.get()
            && self.source.matches(&canvas.editor, frame)
            && self
                .views
                .items
                .iter()
                .any(|(v, _)| !v.placeholder && v.plugin == plugin)
    }
    pub(super) unsafe fn draw(
        &self,
        editor: &crate::editor::Editor,
        frame: Option<&Frame>,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        viewport: (D2D_SIZE_U, u32),
    ) -> Result<()> {
        if !self.views.valid.get() || !self.source.matches(editor, frame) {
            return Ok(());
        }
        let (size, dpi) = viewport;
        if self.views.target.replace(target.as_raw() as usize) != target.as_raw() as usize {
            for (_, p) in &self.views.items {
                p.borrow().release_device_resources();
            }
        }
        let unit = D2D_RECT_F {
            left: 0.,
            top: 0.,
            right: size.width as f32 * 96. / dpi as f32,
            bottom: size.height as f32 * 96. / dpi as f32,
        };
        let _unit = super::render_frame::Clip::push(target, &unit);
        for (visual, presentation) in &self.views.items {
            if self.views.suppressed(visual) {
                continue;
            }
            let [x, y, w, h] = visual.bounds.resolve(self.views.size.get());
            let mut transform = Default::default();
            target.GetTransform(&mut transform);
            let saved = transform;
            transform.M31 += x * transform.M11 + y * transform.M21;
            transform.M32 += x * transform.M12 + y * transform.M22;
            target.SetTransform(&transform);
            let result = {
                let _clip = super::render_frame::Clip::push(
                    target,
                    &D2D_RECT_F {
                        left: 0.,
                        top: 0.,
                        right: w,
                        bottom: h,
                    },
                );
                presentation.borrow().draw(target, brush)
            };
            target.SetTransform(&saved);
            result?;
        }
        Ok(())
    }
}
pub(super) unsafe fn invalidate(hwnd: HWND) {
    let _ = InvalidateRect(Some(hwnd), None, false);
}
pub(super) fn clear(canvas: &mut Canvas) -> bool {
    if let Some(views) = canvas.extension_views.take() {
        views.views.valid.set(false);
        return views.views.cancel(true);
    }
    false
}
