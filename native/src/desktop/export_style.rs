//! Output snapshots explicitly carry node-owned content styles; do not put them in Editor or modify/rebake editable pixels.
use super::*;
use crate::{crop_geometry::Rect, pin_frame_style::Style};

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::desktop) struct Snapshot {
    pub zoom: Option<super::zoom::Request>,
    pub beautify: Option<source_resolution::beautify::Settings>,
    pub style: Style,
    logical: (f64, f64),
    pub(in crate::desktop) translation: Option<super::super::translation_export_bake::Frozen>,
}
impl Snapshot {
    pub(in crate::desktop::export) fn translation_only(
        translation: super::super::translation_export_bake::Frozen,
    ) -> Self {
        Self {
            translation: Some(translation),
            ..Self::default()
        }
    }

    pub(in crate::desktop) fn capture(c: &crate::desktop::canvas::Canvas) -> Self {
        Self::capture_with_frame(c, None)
    }
    pub(in crate::desktop) fn capture_with_frame(
        c: &crate::desktop::canvas::Canvas,
        frame: Option<&crate::desktop::display_frame::Frame>,
    ) -> Self {
        if c.frame_style == Style::default() {
            return Self::default();
        }
        let scale = f64::from(c.viewport.scale);
        let logical = if let Some(mini) = &c.minified {
            let size = mini.geometry().0.annotations.size;
            (size.width, size.height)
        } else if let Some(size) = c.client_size.filter(|s| s.x > 0.0 && s.y > 0.0) {
            (f64::from(size.x), f64::from(size.y))
        } else if let Some(frame) = frame {
            let (w, h) = frame
                .editor
                .as_deref()
                .and_then(Editor::annotation_frame)
                .map_or(
                    (f64::from(frame.image.width), f64::from(frame.image.height)),
                    |r| (r.width, r.height),
                );
            (w * scale, h * scale)
        } else if let Some(crop) = c.editor.annotation_frame() {
            (crop.width * scale, crop.height * scale)
        } else if let Some(image) = &c.image {
            (
                f64::from(image.width) * scale,
                f64::from(image.height) * scale,
            )
        } else {
            (0.0, 0.0)
        };
        Self {
            zoom: None,
            beautify: None,
            style: c.frame_style,
            logical,
            translation: None,
        }
    }
    pub(in crate::desktop) fn capture_output(
        canvas: &crate::desktop::canvas::Canvas,
        frame: Option<&crate::desktop::display_frame::Frame>,
    ) -> Self {
        let mut style = Self::capture_with_frame(canvas, frame);
        style.translation = super::super::translation_layer::visible(canvas, frame);
        style
    }

    fn rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.logical.0,
            height: self.logical.1,
        }
    }
    pub(super) unsafe fn transform(&self, target: &ID2D1RenderTarget, output: (u32, u32)) {
        let mut m = Default::default();
        target.GetTransform(&mut m);
        m.M11 = output.0 as f32 / self.logical.0 as f32;
        m.M22 = output.1 as f32 / self.logical.1 as f32;
        m.M12 = 0.0;
        m.M21 = 0.0;
        m.M31 = 0.0;
        m.M32 = 0.0;
        target.SetTransform(&m);
    }
    pub(super) unsafe fn clip<'a>(
        &self,
        target: &'a ID2D1RenderTarget,
        factory: &ID2D1Factory,
        output: (u32, u32),
        reserve: impl FnOnce(usize) -> Option<crate::byte_budget::Lease>,
    ) -> Result<Option<source_resolution::frame_clip::Clip<'a>>> {
        source_resolution::frame_clip::push_frame(
            target,
            factory,
            self.rect(),
            self.style.radius(),
            output,
            reserve,
        )
    }
    pub(super) unsafe fn border(&self, target: &ID2D1RenderTarget) -> Result<()> {
        if let Some(border) = source_resolution::frame_border::Border::from_style(self.style) {
            border.draw(target, self.rect())?;
        }
        Ok(())
    }
    pub(in crate::desktop) fn compose(
        &self,
        image: &Image,
        editor: &Editor,
        wic: &IWICImagingFactory,
        opacity: f32,
        reserve: impl Fn(usize) -> Option<crate::byte_budget::Lease>,
    ) -> Result<ComposedImage> {
        self.compose_inner(image, editor, wic, opacity, reserve, &false.into())
    }
    fn compose_inner(
        &self,
        image: &Image,
        editor: &Editor,
        wic: &IWICImagingFactory,
        opacity: f32,
        reserve: impl Fn(usize) -> Option<crate::byte_budget::Lease>,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<ComposedImage> {
        use source_resolution::source_blur;
        if let Some(request) = self.zoom {
            return super::zoom::compose(image, editor, self, wic, opacity, request, stop);
        }
        let prepared = if let Some(translation) = &self.translation {
            source_blur::prepare_translation(translation, editor, None, stop)?
        } else if source_blur::needs_hydration(editor) {
            Some(source_blur::hydrate_for_export(image, editor, stop)?)
        } else {
            None
        };
        let editor = prepared.as_ref().unwrap_or(editor);
        if self.style == Style::default() {
            return compose_frame(image, editor, wic, opacity, reserve, None, Some(self));
        }
        if ![self.logical.0, self.logical.1]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= 1_000_000.0)
        {
            return Err(Error::new(
                E_INVALIDARG,
                "Invalid frame style output geometry",
            ));
        }
        compose_frame(image, editor, wic, opacity, reserve, None, Some(self))
    }
    #[cfg(test)]
    pub(in crate::desktop) fn clipboard(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
    ) -> Result<super::super::clipboard_bitmap::Payload> {
        self.clipboard_cancellable(image, editor, opacity, &false.into())
    }
    pub(in crate::desktop) fn clipboard_cancellable(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<super::super::clipboard_bitmap::Payload> {
        let _apartment = Apartment::new()?;
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let bitmap = self.compose_cancellable(image, editor, &wic, opacity, stop)?;
        let bitmap = if let Some(settings) = &self.beautify {
            let wrapped = source_resolution::beautify::apply(&bitmap.bitmap, settings, stop)?;
            drop(bitmap);
            let lease = crate::pixels::reserve(wrapped.pixels.len()).ok_or_else(|| {
                Error::new(
                    windows::Win32::Foundation::E_OUTOFMEMORY,
                    "Beautify clipboard budget exhausted",
                )
            })?;
            let bmp = unsafe {
                wic.CreateBitmapFromMemory(
                    wrapped.width,
                    wrapped.height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    wrapped.width * 4,
                    &wrapped.pixels,
                )?
            };
            ComposedImage {
                bitmap: bmp,
                _lease: lease,
            }
        } else {
            bitmap
        };
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Error::from(windows::Win32::Foundation::E_ABORT));
        }
        let (stream, size) = encode_bitmap(&wic, &bitmap.bitmap)?;
        let dibv5 = super::super::clipboard_bitmap::encode(&wic, &bitmap.bitmap)?;
        drop(bitmap);
        Ok(super::super::clipboard_bitmap::Payload {
            png: stream_pixels(stream, size)?,
            dibv5,
        })
    }
    pub(in crate::desktop) fn compose_cancellable(
        &self,
        image: &Image,
        editor: &Editor,
        wic: &IWICImagingFactory,
        opacity: f32,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<ComposedImage> {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Error::from(windows::Win32::Foundation::E_ABORT));
        }
        self.compose_inner(image, editor, wic, opacity, crate::pixels::reserve, stop)
    }
    #[cfg(test)]
    pub(in crate::desktop) fn png(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
    ) -> Result<(crate::pixels::Pixels, crate::desktop::drag_preview::Preview)> {
        self.drag_png(
            image,
            editor,
            opacity,
            &Default::default(),
            &std::sync::atomic::AtomicBool::new(false),
        )
    }
    pub(in crate::desktop) fn drag_png(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
        mark: &watermark::Settings,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(crate::pixels::Pixels, crate::desktop::drag_preview::Preview)> {
        let (png, preview) =
            self.drag_png_with_preview(image, editor, opacity, mark, stop, true)?;
        Ok((png, preview.expect("drag preview was requested")))
    }

    pub(in crate::desktop) fn drag_png_with_preview(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
        mark: &watermark::Settings,
        stop: &std::sync::atomic::AtomicBool,
        need_preview: bool,
    ) -> Result<(
        crate::pixels::Pixels,
        Option<crate::desktop::drag_preview::Preview>,
    )> {
        let _apartment = Apartment::new()?;
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let bitmap = self.compose_cancellable(image, editor, &wic, opacity, stop)?;
        watermark::paint_default(&bitmap.bitmap, mark, stop)?;
        let preview = need_preview
            .then(|| crate::desktop::drag_preview::prepare(&wic, &bitmap.bitmap))
            .transpose()?;
        let (stream, size) = encode_bitmap(&wic, &bitmap.bitmap)?;
        drop(bitmap);
        Ok((stream_pixels(stream, size)?, preview))
    }
    pub(in crate::desktop) fn encoded_png(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
    ) -> Result<crate::pixels::Pixels> {
        let _apartment = Apartment::new()?;
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let bitmap = self.compose(image, editor, &wic, opacity, crate::pixels::reserve)?;
        let (stream, size) = encode_bitmap(&wic, &bitmap.bitmap)?;
        drop(bitmap);
        stream_pixels(stream, size)
    }
    /// Optimize flattened composite ONLY for AI handoff (solid-margin trim + downscale-only resize).
    pub(in crate::desktop) fn encoded_optimized_png(
        &self,
        image: &Image,
        editor: &Editor,
        opacity: f32,
        vision: otter_core::wave3_prefs::AiVisionPrefs,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(
        crate::pixels::Pixels,
        otter_core::ai_vision_optimize::Transform,
    )> {
        let _apartment = Apartment::new()?;
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let composed = self.compose_cancellable(image, editor, &wic, opacity, stop)?;
        let (mut w, mut h) = (0u32, 0u32);
        unsafe { composed.bitmap.GetSize(&mut w, &mut h)? };
        // No geometry change: encode the already composited bitmap rather than
        // round-tripping a full-resolution image through two pixel buffers.
        if !vision.trim_solid_margins
            && vision
                .max_long_edge
                .limit_px()
                .is_none_or(|limit| w.max(h) <= limit)
        {
            if stop.load(std::sync::atomic::Ordering::Acquire) {
                return Err(Error::from(windows::Win32::Foundation::E_ABORT));
            }
            let (stream, size) = encode_bitmap(&wic, &composed.bitmap)?;
            drop(composed);
            return Ok((
                stream_pixels(stream, size)?,
                otter_core::ai_vision_optimize::Transform::identity(w, h),
            ));
        }
        let byte_len = checked_image_bytes(w, h)
            .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid AI handoff image dimensions"))?;
        let raw_lease = crate::pixels::reserve(byte_len).ok_or_else(|| {
            Error::new(
                windows::Win32::Foundation::E_OUTOFMEMORY,
                "AI handoff pixel budget exhausted",
            )
        })?;
        let mut raw = vec![0u8; byte_len];
        unsafe {
            composed
                .bitmap
                .CopyPixels(std::ptr::null(), w * 4, &mut raw)?;
        }
        drop(composed);
        let opt = otter_core::ai_vision_optimize::optimize_cancellable(w, h, &raw, vision, stop)
            .ok_or_else(|| {
                if stop.load(std::sync::atomic::Ordering::Acquire) {
                    return Error::from(windows::Win32::Foundation::E_ABORT);
                }
                Error::new(
                    windows::Win32::Foundation::E_OUTOFMEMORY,
                    "AI vision optimization budget exhausted",
                )
            })?;
        drop(raw);
        drop(raw_lease);
        let _bitmap_lease = crate::pixels::reserve(opt.pixels.len())
            .ok_or_else(|| Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
        let bmp = unsafe {
            wic.CreateBitmapFromMemory(
                opt.width,
                opt.height,
                &GUID_WICPixelFormat32bppPBGRA,
                opt.width * 4,
                &opt.pixels,
            )?
        };
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Error::from(windows::Win32::Foundation::E_ABORT));
        }
        let (stream, size) = encode_bitmap(&wic, &bmp)?;
        drop(bmp);
        drop(_bitmap_lease);
        let transform = opt.transform;
        drop(opt);
        Ok((stream_pixels(stream, size)?, transform))
    }
    pub(in crate::desktop) fn save_incremented(
        &self,
        directory: &Path,
        stem: &str,
        image: &Image,
        editor: &Editor,
        opacity: f32,
        mark: &watermark::Settings,
    ) -> std::result::Result<(std::path::PathBuf, (u32, u32)), String> {
        save_allocated(image, editor, opacity, Some(self), mark, || {
            crate::file_naming::allocate::create_unique_file(
                directory,
                stem,
                Some("png"),
                &std::sync::atomic::AtomicBool::new(false),
            )
        })
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "export_style_tests.rs"]
mod tests;
