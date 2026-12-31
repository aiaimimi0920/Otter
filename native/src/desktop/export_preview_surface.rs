//! Cache only a reduced, already composited PBGRA image. Never resize the raw
//! source and replay full-resolution redaction coordinates on the thumbnail.
use super::*;
use crate::desktop::{drag_preview, thumbnail_display};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows::Win32::Foundation::E_OUTOFMEMORY;
#[path = "export_preview_lens.rs"]
pub(in crate::desktop) mod lens;

#[derive(Clone)]
pub(in crate::desktop) struct Draft {
    pub source: Arc<codec::Source>,
    pub format: codec::Format,
    pub wrapper: Option<source_resolution::beautify::Settings>,
    pub mark: Option<(watermark::Settings, Option<String>)>,
    pub clock: Arc<watermark::Clock>,
}
impl Draft {
    /// Approximate file size from the bounded composed thumbnail, never encode full output on the UI thread.
    pub fn estimate(&self, image: &Image, stop: &AtomicBool) -> Result<Option<u64>> {
        let Some(request) = self.source.style.zoom else {
            return Ok(None);
        };
        let mut full = request.snapshot.display_size;
        if let Some(s) = &self.wrapper {
            let c = otter_core::beautify_layout::Canvas::fit(
                full,
                s.padding,
                s.header.height(),
                s.ratio,
            )
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
            full = (c.width, c.height);
        }
        let thumbnail = codec::Source {
            image: image.clone(),
            editor: Default::default(),
            style: Default::default(),
            opacity: 1.,
        };
        let encoded = thumbnail.encode_wrapped(self.format, None, None, stop, |_, _| Ok(()))?;
        let area = u64::from(full.0) * u64::from(full.1);
        let small = u64::from(image.width) * u64::from(image.height);
        Ok(Some(
            (encoded.len() as u64).saturating_mul(area) / small.max(1),
        ))
    }
    fn watermark(&self) -> Option<watermark::Layer<'_>> {
        self.mark.as_ref().map(|(settings, app)| watermark::Layer {
            settings,
            app: app.as_deref(),
            clock: &self.clock,
        })
    }
    pub fn flatten_png(&self, stop: &AtomicBool) -> Result<Image> {
        if self.format != codec::Format::Png {
            return Err(Error::from(E_INVALIDARG));
        }
        self.source
            .flatten_png(self.wrapper.as_ref(), self.watermark(), stop)
    }
    #[cfg(test)]
    pub fn encode(&self, stop: &AtomicBool) -> Result<crate::pixels::Pixels> {
        self.encode_measured(stop, &mut (0, 0))
    }
    pub fn encode_measured(
        &self,
        stop: &AtomicBool,
        extent: &mut (u32, u32),
    ) -> Result<crate::pixels::Pixels> {
        self.source.encode_wrapped(
            self.format,
            self.wrapper.as_ref(),
            self.watermark(),
            stop,
            |_, bitmap| unsafe { bitmap.GetSize(&mut extent.0, &mut extent.1) },
        )
    }
}

struct Flat {
    small: Image,
    before: Image,
    full: (u32, u32),
}
#[derive(Default)]
pub(in crate::desktop) struct Cache(OnceLock<Flat>);
impl Cache {
    pub fn before(&self) -> Option<&Image> {
        self.0.get().map(|flat| &flat.before)
    }
    pub fn extent(&self) -> Option<(u32, u32)> {
        self.0.get().map(|flat| flat.full)
    }
    pub fn render(
        &self,
        draft: &Draft,
        diagnostic: bool,
        stop: &AtomicBool,
    ) -> Result<(Image, Option<lens::Outcome>)> {
        let _apt = Apartment::new()?;
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            if self.0.get().is_none() {
                let src = &draft.source;
                let composed = src.style.compose_cancellable(
                    &src.image,
                    &src.editor,
                    &wic,
                    src.opacity,
                    stop,
                )?;
                let (mut w, mut h) = (0, 0);
                composed.bitmap.GetSize(&mut w, &mut h)?;
                let (width, height) = drag_preview::bounded_dimensions(w, h, 384)?;
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(
                    &composed.bitmap,
                    width,
                    height,
                    WICBitmapInterpolationModeFant,
                )?;
                let size = (width * height * 4) as usize;
                let lease =
                    crate::pixels::reserve(size).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
                let mut data = vec![0; size];
                scaler.CopyPixels(std::ptr::null(), width * 4, &mut data)?;
                // Immutable per modal. Even a superseded style can populate its base.
                let small = Image {
                    width,
                    height,
                    pixels: crate::pixels::Pixels::from_reserved(data, lease),
                };
                let before = thumbnail_display::export_preview(small.clone(), false)
                    .map_err(|e| Error::new(E_FAIL, format!("Flattened preview: {e:?}")))?;
                let _ = self.0.set(Flat {
                    small,
                    before,
                    full: (w, h),
                });
            }
            if stop.load(Ordering::Acquire) {
                return Err(Error::from(windows::Win32::Foundation::E_ABORT));
            }
            let base = self.0.get().unwrap();
            let (image, full) = if let Some(s) = &draft.wrapper {
                let scale = base.small.width.max(base.small.height) as f64
                    / base.full.0.max(base.full.1) as f64;
                let dims = otter_core::beautify_layout::Canvas::fit(
                    base.full,
                    s.padding,
                    s.header.height(),
                    s.ratio,
                )
                .ok_or_else(|| Error::from(E_INVALIDARG))?;
                (
                    source_resolution::beautify::compose_scaled(&base.small, s, scale, stop)?,
                    (dims.width, dims.height),
                )
            } else {
                (base.small.clone(), base.full)
            };
            let _lease = crate::pixels::reserve(image.pixels.len())
                .ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
            let bmp = wic.CreateBitmapFromMemory(
                image.width,
                image.height,
                &GUID_WICPixelFormat32bppPBGRA,
                image.width * 4,
                &image.pixels,
            )?;
            if let Some(mark) = draft.watermark() {
                watermark::paint_scaled(&bmp, mark, stop, [full.0, full.1])?;
            }
            let preview = drag_preview::prepare_bounded_pbgra(&wic, &bmp, 384)?;
            let image = Image {
                width: preview.width,
                height: preview.height,
                pixels: preview.pixels,
            };
            let diagnostic = if diagnostic {
                draft
                    .watermark()
                    .filter(|m| m.settings.invisible.enabled)
                    .map(|m| lens::measure(&image, full, m, draft.format, stop))
                    .transpose()?
            } else {
                None
            };
            let show = thumbnail_display::export_preview(image, draft.format.white_matte())
                .map_err(|e| Error::new(E_FAIL, format!("Export preview: {e:?}")))?;
            Ok((show, diagnostic))
        }
    }
}
