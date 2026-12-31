//! Read only Otter's own just-submitted presentation. Never capture an HWND,
//! desktop DC, document image, editor layer, or lower magnifier pass.
use super::render_surface::RenderSurface;
use crate::pixels::{reserve, Pixels};
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::*;

pub(super) struct Flat {
    pub size: [u32; 2],
    pub pixels: Pixels,
}
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Strip {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}
impl Flat {
    // Explicit opt-in, once per view generation. Bound both staging and CPU
    // copy; a budget rejection never causes fallback to a cheaper raw image.
    pub(super) fn copy(size: [u32; 2], fill: impl FnOnce(&mut [u8]) -> Result<()>) -> Result<Self> {
        let count = crate::viewport::checked_image_bytes(size[0], size[1])
            .filter(|n| *n <= 64 * 1024 * 1024)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let mut lease = reserve(count).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(count)
            .map_err(|_| Error::from(E_OUTOFMEMORY))?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(E_OUTOFMEMORY.into());
        }
        bytes.resize(count, 0);
        fill(&mut bytes)?;
        Ok(Self {
            size,
            pixels: Pixels::from_reserved(bytes, lease),
        })
    }
    pub(super) fn submitted(surface: &RenderSurface, strip: Strip) -> Result<Self> {
        match surface {
            RenderSurface::D3d11(s) => s.ruler_frame(strip),
            RenderSurface::Software(s) => s.ruler_frame(strip),
            RenderSurface::D3d12(s) => s.ruler_frame(strip),
        }
    }
}

struct Map<'a>(&'a ID3D11DeviceContext, &'a ID3D11Texture2D);
impl Drop for Map<'_> {
    fn drop(&mut self) {
        unsafe { self.0.Unmap(self.1, 0) };
    }
}

pub(super) unsafe fn texture(
    device: &ID3D11Device,
    submitted: &ID3D11Texture2D,
    strip: Strip,
) -> Result<Flat> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    submitted.GetDesc(&mut desc);
    if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || desc.SampleDesc.Count != 1 {
        return Err(E_INVALIDARG.into());
    }
    if !strip.fits(desc.Width, desc.Height) {
        return Err(E_INVALIDARG.into());
    }
    desc.Width = strip.w;
    desc.Height = strip.h;
    Flat::copy([strip.w, strip.h], |out| {
        let stride = desc.Width as usize * 4;
        let aligned = (stride + 255) & !255;
        let mut lease =
            reserve(aligned * desc.Height as usize).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging = staging.ok_or_else(|| Error::from(E_FAIL))?;
        let context = device.GetImmediateContext()?;
        let region = D3D11_BOX {
            left: strip.x,
            top: strip.y,
            front: 0,
            right: strip.x + strip.w,
            bottom: strip.y + strip.h,
            back: 1,
        };
        context.CopySubresourceRegion(&staging, 0, 0, 0, 0, submitted, 0, Some(&region));
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let _mapped = Map(&context, &staging);
        let pitch = map.RowPitch as usize;
        if map.pData.is_null() || pitch < stride || !lease.grow_to(pitch * desc.Height as usize) {
            return Err(E_FAIL.into());
        }
        for (y, row) in out.chunks_exact_mut(stride).enumerate() {
            row.copy_from_slice(std::slice::from_raw_parts(
                map.pData.cast::<u8>().add(y * pitch),
                stride,
            ));
        }
        Ok(())
    })
}
impl Strip {
    pub fn fits(self, width: u32, height: u32) -> bool {
        (self.w == 1 || self.h == 1)
            && self.w > 0
            && self.h > 0
            && self.x.checked_add(self.w).is_some_and(|r| r <= width)
            && self.y.checked_add(self.h).is_some_and(|b| b <= height)
    }
}
