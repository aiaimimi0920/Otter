//! Manual export formats consume the same immutable, premultiplied display composite.
use super::*;
use crate::pixels::Pixels;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::Foundation::{E_ABORT, E_OUTOFMEMORY};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) enum Format {
    Png,
    Jpeg(u8),
    WebpLossless,
    WebpLossy(u8),
}
impl Format {
    pub fn white_matte(self) -> bool {
        matches!(self, Self::Jpeg(_))
    }
    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg(_) => "jpg",
            Self::WebpLossless | Self::WebpLossy(_) => "webp",
        }
    }
    pub fn accepts(self, path: &Path) -> bool {
        path.extension().and_then(|v| v.to_str()).is_some_and(|v| {
            v.eq_ignore_ascii_case(self.ext())
                || matches!(self, Self::Jpeg(_)) && v.eq_ignore_ascii_case("jpeg")
        })
    }
}
pub(in crate::desktop) struct Source {
    pub image: Image,
    pub editor: Editor,
    pub style: style::Snapshot,
    pub opacity: f32,
}
fn budget() -> Error {
    Error::new(E_OUTOFMEMORY, "Image encoding budget exhausted")
}
fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(Error::new(E_ABORT, "Export cancelled"))
    } else {
        Ok(())
    }
}

/// Only the final, private WIC composite may be modified. A missing lock or
/// non-packed layout can fall back to CopyPixels, but never retry an embed.
fn embed_png_in_place(
    bitmap: &IWICBitmap,
    size: [u32; 2],
    bytes: usize,
    mark: watermark::Layer<'_>,
) -> Result<bool> {
    let flags = (WICBitmapLockRead.0 | WICBitmapLockWrite.0) as u32;
    let Ok(lock) = (unsafe { bitmap.Lock(std::ptr::null(), flags) }) else {
        return Ok(false);
    };
    let (mut capacity, mut pointer) = (0, std::ptr::null_mut());
    if unsafe { lock.GetStride() }.ok() != Some(size[0] * 4)
        || unsafe { lock.GetDataPointer(&mut capacity, &mut pointer) }.is_err()
        || pointer.is_null()
        || bytes > capacity as usize
    {
        return Ok(false);
    }
    // The exclusive read/write lock covers the checked PBGRA extent. Release
    // both the slice and lock before WriteSource reads the bitmap.
    let pixels = unsafe { std::slice::from_raw_parts_mut(pointer, bytes) };
    watermark::embed_invisible_bgra(pixels, size, mark, false)?;
    Ok(true)
}

impl Source {
    #[cfg(test)]
    pub fn encode(&self, fmt: Format, stop: &AtomicBool) -> Result<Pixels> {
        self.encode_wrapped(fmt, None, None, stop, |_, _| Ok(()))
    }
    fn composite(
        &self,
        wic: &IWICImagingFactory,
        wrapper: Option<&source_resolution::beautify::Settings>,
        mark: Option<watermark::Layer<'_>>,
        stop: &AtomicBool,
    ) -> Result<ComposedImage> {
        let composed =
            self.style
                .compose_cancellable(&self.image, &self.editor, wic, self.opacity, stop)?;
        let composed = if let Some(settings) = wrapper {
            let wrapped = source_resolution::beautify::apply(&composed.bitmap, settings, stop)?;
            drop(composed);
            let lease = crate::pixels::reserve(wrapped.pixels.len()).ok_or_else(budget)?;
            let bitmap = unsafe {
                wic.CreateBitmapFromMemory(
                    wrapped.width,
                    wrapped.height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    wrapped.width * 4,
                    &wrapped.pixels,
                )?
            };
            ComposedImage {
                bitmap,
                _lease: lease,
            }
        } else {
            composed
        };
        if let Some(mark) = mark {
            if mark.settings.enabled {
                unsafe { watermark::paint(&composed.bitmap, mark, stop)? };
            }
        }
        Ok(composed)
    }

    /// Page planning sees the same fully flattened pixels as PNG, including
    /// invisible marks embedded once in the full image, never the raw source.
    pub(super) fn flatten_png(
        &self,
        wrapper: Option<&source_resolution::beautify::Settings>,
        mark: Option<watermark::Layer<'_>>,
        stop: &AtomicBool,
    ) -> Result<Image> {
        check(stop)?;
        let _apt = Apartment::new()?;
        let wic =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let composed = self.composite(&wic, wrapper, mark, stop)?;
        let (mut width, mut height) = (0, 0);
        unsafe {
            composed.bitmap.GetSize(&mut width, &mut height)?;
        }
        let n = checked_image_bytes(width, height).ok_or_else(budget)?;
        check(stop)?;
        let mut lease = crate::pixels::reserve(n).ok_or_else(budget)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(n).map_err(|_| budget())?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(budget());
        }
        bytes.resize(n, 0);
        unsafe {
            composed
                .bitmap
                .CopyPixels(std::ptr::null(), width * 4, &mut bytes)?;
        }
        drop(composed);
        check(stop)?;
        if let Some(layer) = mark.filter(|m| m.settings.invisible.enabled) {
            watermark::embed_invisible_bgra(&mut bytes, [width, height], layer, false)?;
        }
        Ok(Image {
            width,
            height,
            pixels: Pixels::from_reserved(bytes, lease),
        })
    }

    pub(in crate::desktop) fn encode_wrapped(
        &self,
        fmt: Format,
        wrapper: Option<&source_resolution::beautify::Settings>,
        mark: Option<watermark::Layer<'_>>,
        stop: &AtomicBool,
        thumbnail: impl FnOnce(&IWICImagingFactory, &IWICBitmap) -> Result<()>,
    ) -> Result<Pixels> {
        check(stop)?;
        let _apt = Apartment::new()?;
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let composed = self.composite(&wic, wrapper, mark, stop)?;
        thumbnail(&wic, &composed.bitmap)?;
        let (mut w, mut h) = (0, 0);
        unsafe {
            composed.bitmap.GetSize(&mut w, &mut h)?;
        }
        let n = checked_image_bytes(w, h).ok_or_else(budget)?;
        check(stop)?;
        let workspace = match fmt {
            Format::Png => n + h as usize + n.div_ceil(16384) * 64 + 65536,
            Format::Jpeg(1..=100) => n
                .checked_mul(2)
                .and_then(|v| v.checked_add(65536))
                .ok_or_else(budget)?,
            Format::Jpeg(_) => return Err(Error::new(E_INVALIDARG, "Invalid JPEG quality")),
            // VP8 owns padded source/reconstruction planes and assembles both
            // partitions, the frame and RIFF in memory. Charge padded dimensions
            // even for one-pixel-wide images; transfer the final allocation.
            Format::WebpLossy(1..=100)
                if w <= tiny_webp::MAX_DIMENSION && h <= tiny_webp::MAX_DIMENSION =>
            {
                (w.div_ceil(16) as usize)
                    .checked_mul(h.div_ceil(16) as usize)
                    .and_then(|v| v.checked_mul(16 * 16 * 32))
                    .and_then(|v| v.checked_add(1024 * 1024))
                    .ok_or_else(budget)?
            }
            Format::WebpLossy(_) => {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Invalid lossy WebP dimensions or quality",
                ))
            }
            // VP8L builds a full transformed copy and a growing internal bitstream.
            Format::WebpLossless => n
                .checked_mul(5)
                .and_then(|v| v.checked_add(512 * 1024))
                .ok_or_else(budget)?,
        };
        let mut encoding = crate::pixels::reserve(workspace).ok_or_else(budget)?;
        let invisible = mark.filter(|m| m.settings.invisible.enabled);
        if fmt == Format::Png
            && match invisible {
                Some(layer) => embed_png_in_place(&composed.bitmap, [w, h], n, layer)?,
                None => true,
            }
        {
            check(stop)?;
            let (stream, size) = encode_bitmap(&wic, &composed.bitmap)?;
            drop(composed);
            check(stop)?;
            return stream_pixels(stream, size);
        }
        let _staging = crate::pixels::reserve(n).ok_or_else(budget)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(n).map_err(|_| budget())?;
        pixels.resize(n, 0);
        unsafe {
            composed
                .bitmap
                .CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        }
        drop(composed);
        if let Some(mark) = invisible {
            let lossy = matches!(fmt, Format::Jpeg(_) | Format::WebpLossy(_));
            watermark::embed_invisible_bgra(&mut pixels, [w, h], mark, lossy)?;
            check(stop)?;
        }
        if fmt == Format::Png {
            let bmp = unsafe {
                wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &pixels)?
            };
            let (stream, size) = encode_bitmap(&wic, &bmp)?;
            drop(bmp);
            check(stop)?;
            return stream_pixels(stream, size);
        }
        match fmt {
            Format::Jpeg(q) => {
                for i in 0..n / 4 {
                    if i % 65536 == 0 {
                        check(stop)?;
                    }
                    let white = 255 - pixels[4 * i + 3];
                    for j in 0..3 {
                        pixels[3 * i + j] = pixels[4 * i + j].saturating_add(white);
                    }
                }
                let (stream, size) = unsafe { jpeg(&wic, w, h, q, &pixels[..n / 4 * 3])? };
                check(stop)?;
                stream_pixels(stream, size)
            }
            Format::WebpLossless | Format::WebpLossy(_) => {
                for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
                    if i % 65536 == 0 {
                        check(stop)?;
                    }
                    let a = u32::from(p[3]);
                    for c in &mut p[..3] {
                        *c = (u32::from(*c) * 255 + a / 2)
                            .checked_div(a)
                            .unwrap_or(0)
                            .min(255) as u8;
                    }
                    p.swap(0, 2);
                }
                if let Format::WebpLossy(q) = fmt {
                    check(stop)?;
                    let mut opts = tiny_webp::Options::default();
                    opts.quality = q;
                    let bytes = tiny_webp::encode_rgba(&pixels, w, h, &opts)
                        .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
                    check(stop)?;
                    let out = encoding.split(bytes.capacity()).ok_or_else(budget)?;
                    return Ok(Pixels::from_reserved(bytes, out));
                }
                let lease = crate::pixels::reserve(0).ok_or_else(budget)?;
                let mut out = Sink {
                    bytes: Vec::new(),
                    lease,
                    stop,
                };
                image_webp::WebPEncoder::new(&mut out)
                    .encode(&pixels, w, h, image_webp::ColorType::Rgba8)
                    .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
                check(stop)?;
                Ok(Pixels::from_reserved(out.bytes, out.lease))
            }
            Format::Png => unreachable!(),
        }
    }
}
struct Sink<'a> {
    bytes: Vec<u8>,
    lease: crate::byte_budget::Lease,
    stop: &'a AtomicBool,
}
impl io::Write for Sink<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::other("Export cancelled"));
        }
        let size = self
            .bytes
            .len()
            .checked_add(buf.len())
            .filter(|n| *n <= 257 * 1024 * 1024)
            .ok_or_else(|| io::Error::other("WebP output too large"))?;
        if !self.lease.grow_to(size) {
            return Err(io::Error::other(budget()));
        }
        self.bytes
            .try_reserve_exact(buf.len())
            .map_err(io::Error::other)?;
        if !self.lease.grow_to(self.bytes.capacity()) {
            return Err(io::Error::other(budget()));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
unsafe fn jpeg(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    q: u8,
    pixels: &[u8],
) -> Result<(IStream, u64)> {
    use windows::{
        core::PWSTR,
        Win32::System::{
            Com::StructuredStorage::PROPBAG2,
            Variant::{VARIANT, VT_R4},
        },
    };
    let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
    let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let (mut frame, mut bag) = (None, None);
    enc.CreateNewFrame(&mut frame, &mut bag)?;
    let bag = bag.ok_or_else(|| Error::new(E_FAIL, "JPEG encoder has no quality control"))?;
    let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
    let prop = PROPBAG2 {
        pstrName: PWSTR(name.as_mut_ptr()),
        ..Default::default()
    };
    let mut quality = VARIANT::default();
    (*quality.Anonymous.Anonymous).vt = VT_R4;
    (*quality.Anonymous.Anonymous).Anonymous.fltVal = f32::from(q) / 100.;
    bag.Write(1, &prop, &quality)?;
    let frame = frame.ok_or_else(|| Error::new(E_FAIL, "Missing JPEG frame"))?;
    frame.Initialize(&bag)?;
    frame.SetSize(w, h)?;
    let mut format = GUID_WICPixelFormat24bppBGR;
    frame.SetPixelFormat(&mut format)?;
    if format != GUID_WICPixelFormat24bppBGR {
        return Err(Error::new(E_FAIL, "Unsupported JPEG pixel format"));
    }
    frame.WritePixels(h, w * 3, pixels)?;
    frame.Commit()?;
    enc.Commit()?;
    let mut stat = STATSTG::default();
    stream.Stat(&mut stat, STATFLAG_NONAME)?;
    if !(1..=257 * 1024 * 1024).contains(&stat.cbSize) {
        return Err(budget());
    }
    stream.Seek(0, STREAM_SEEK_SET, None)?;
    Ok((stream, stat.cbSize))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "export_codec_tests.rs"]
mod tests;
