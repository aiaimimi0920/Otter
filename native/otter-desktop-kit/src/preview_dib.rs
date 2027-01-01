//! Reusable monotonic GDI DIBSection surface for bounded strip and recording previews.
use crate::{byte_budget::Lease, pixels, viewport::checked_image_bytes};
use otter_core::{
    raster_strip::{render_preview_strided, PreviewOp},
    raster_strip_sample::StripView,
};
use std::mem::size_of;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};

pub const MAX_PREVIEW_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub struct Dib {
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
