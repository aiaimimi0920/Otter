//! Reusable monotonic GDI DIBSection surface and bounded D2D lower-layer scene thumbnail for strip preview.
use super::super::{
    annotations, canvas::Canvas, effect_cache, image::Image, render_frame, Apartment,
};
use crate::{
    byte_budget::Lease,
    pixels::{self, Pixels},
    raster_strip::{render_preview_strided, PreviewOp},
    raster_strip_sample::StripView,
    viewport::{checked_image_bytes, Point, Viewport},
};
use std::mem::size_of;
use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

pub(super) const MAX_PREVIEW_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(in crate::desktop) struct Dib {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    cap: (u32, u32),
    lease: Option<Lease>,
}

impl Dib {
    pub fn allocated_bytes(&self) -> usize {
        (self.cap.0 as usize)
            .saturating_mul(self.cap.1 as usize)
            .saturating_mul(4)
    }

    pub unsafe fn render(
        &mut self,
        base: (&[u8], (u32, u32)),
        ann: Option<(&[u8], (u32, u32))>,
        vis: StripView,
        op: PreviewOp,
        size: (u32, u32),
    ) -> Option<HDC> {
        if !self.ensure_capped(size.0, size.1, MAX_PREVIEW_BYTES, (720, 1120)) {
            return None;
        }
        let stride = self.cap.0 as usize * 4;
        let dst = std::slice::from_raw_parts_mut(self.bits, stride.checked_mul(size.1 as usize)?);
        render_preview_strided(base, ann, vis, op, dst, stride, size);
        Some(self.dc)
    }

    pub unsafe fn paint_custom(
        &mut self,
        (pw, ph): (u32, u32),
        max_bytes: usize,
        paint: impl FnOnce(&mut [u8], usize),
    ) -> Option<HDC> {
        if !self.ensure_capped(pw, ph, max_bytes, (4096, 4096)) {
            return None;
        }
        let stride = self.cap.0 as usize * 4;
        let slice =
            std::slice::from_raw_parts_mut(self.bits, stride.checked_mul(self.cap.1 as usize)?);
        paint(slice, stride);
        Some(self.dc)
    }

    unsafe fn ensure_capped(
        &mut self,
        pw: u32,
        ph: u32,
        max_bytes: usize,
        (max_w, max_h): (u32, u32),
    ) -> bool {
        if !self.bits.is_null() && pw <= self.cap.0 && ph <= self.cap.1 {
            return true;
        }
        let grow = |r: u32, c: u32, m: u32| {
            if m <= 1120 {
                m.max(r)
            } else {
                r.max(c + c / 2)
                    .max(1024)
                    .next_multiple_of(256)
                    .min(m)
                    .max(r)
            }
        };
        let (mut cw, mut ch) = (grow(pw, self.cap.0, max_w), grow(ph, self.cap.1, max_h));
        if checked_image_bytes(cw, ch).is_none_or(|b| b > max_bytes) {
            (cw, ch) = (pw, ph);
        }
        let Some(alloc_bytes) = checked_image_bytes(cw, ch).filter(|&b| b <= max_bytes) else {
            return false;
        };
        let Some(new_lease) = pixels::reserve(alloc_bytes) else {
            return false;
        };
        if self.dc.is_invalid() {
            self.dc = CreateCompatibleDC(None);
            if self.dc.is_invalid() {
                return false;
            }
        }
        let mut info = BITMAPINFO::default();
        let hdr = &mut info.bmiHeader;
        hdr.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        (hdr.biWidth, hdr.biHeight, hdr.biPlanes, hdr.biBitCount) =
            (cw as i32, -(ch as i32), 1, 32);
        let mut raw = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut raw, None, 0)
        else {
            return false;
        };
        if bmp.is_invalid() || raw.is_null() {
            if !bmp.is_invalid() {
                let _ = DeleteObject(bmp.into());
            }
            return false;
        }
        let prev = SelectObject(self.dc, bmp.into());
        if self.bitmap.is_invalid() {
            self.old = prev;
        } else {
            let _ = DeleteObject(self.bitmap.into());
        }
        self.bitmap = bmp;
        self.bits = raw.cast();
        self.cap = (cw, ch);
        self.lease = Some(new_lease);
        true
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                if !self.bitmap.is_invalid() {
                    let _ = SelectObject(self.dc, self.old);
                    let _ = DeleteObject(self.bitmap.into());
                }
                let _ = DeleteDC(self.dc);
            }
        }
    }
}

/// Build one bounded, protected lower-layer composition for the gesture, never a full-resolution export.
pub(in crate::desktop) unsafe fn thumbnail(canvas: &Canvas) -> Result<Image> {
    let invalid = || Error::new(E_FAIL, "Cannot prepare strip preview");
    let (view, (width, height), pixels) = super::thumbnail_layers(canvas).ok_or_else(invalid)?;
    let editor = canvas
        .editor
        .strip_preview_snapshot()
        .map_err(|_| invalid())?;
    let _apartment = Apartment::new()?;
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let bytes = pixels.len();
    let _gpu_lease = pixels::reserve(bytes * 2).ok_or_else(invalid)?;
    let output = wic.CreateBitmap(
        width,
        height,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapCacheOnLoad,
    )?;
    let format = D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
    };
    let target = canvas.factory.CreateWicBitmapRenderTarget(
        &output,
        &D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: format,
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        },
    )?;
    let bitmap = target.CreateBitmap(
        D2D_SIZE_U { width, height },
        Some(pixels.as_ptr().cast()),
        width * 4,
        &D2D1_BITMAP_PROPERTIES {
            pixelFormat: format,
            dpiX: 96.0,
            dpiY: 96.0,
        },
    )?;
    let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
    let mut lens = None;
    let vp = Viewport {
        origin: Point::default(),
        scale: 1.0,
    };
    render_frame::draw(&target, || {
        annotations::magnifier::scene(
            &mut lens,
            &target,
            editor.has_lens(),
            false,
            pixels::reserve,
            |t, pass| {
                t.Clear(Some(&D2D1_COLOR_F::default()));
                let _restore = render_frame::save_transform(t);
                let mut doc = Default::default();
                t.GetTransform(&mut doc);
                let original = doc;
                let (sx, sy) = (
                    width as f32 / view.frame.width as f32,
                    height as f32 / view.frame.height as f32,
                );
                (doc.M11, doc.M22, doc.M31, doc.M32) =
                    (sx, sy, -view.frame.x as f32 * sx, -view.frame.y as f32 * sy);
                t.SetTransform(&doc);
                let mut cache = effect_cache::Cache::default();
                annotations::draw_scene(
                    t,
                    &brush,
                    &editor,
                    vp,
                    Default::default(),
                    &mut cache,
                    pass,
                    Some(annotations::RasterScene {
                        source: annotations::sampling::layers(&canvas.editor),
                        opacity: 1.0,
                        allow_blur: true,
                        individual_planes: true,
                        sharp: &mut |_| {
                            let _restore = render_frame::save_transform(t);
                            t.SetTransform(&original);
                            t.DrawBitmap(
                                &bitmap,
                                None,
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            Ok(())
                        },
                        border: &mut || Ok(()),
                    }),
                )
            },
        )
    })?;
    let mut lease = pixels::reserve(bytes).ok_or_else(invalid)?;
    let mut data = Vec::new();
    data.try_reserve_exact(bytes).map_err(|_| invalid())?;
    if !lease.grow_to(data.capacity()) {
        return Err(invalid());
    }
    data.resize(bytes, 0);
    output.CopyPixels(std::ptr::null(), width * 4, &mut data)?;
    Ok(Image {
        width,
        height,
        pixels: Pixels::from_reserved(data, lease),
    })
}
