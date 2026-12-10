//! Single-stream WGC monitor texture cache with dynamic viewport readback.
//! Copies fresh WGC frames to one private GPU texture and drops the WGC frame
//! immediately so stationary-desktop follow-cursor pans read back at 60fps.
use super::{failed, same_size, stream};
use crate::{capture_readback, capture_target, pixels};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11DeviceContext, ID3D11Texture2D, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};

fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::other("recording cancelled"))
    } else {
        Ok(())
    }
}

struct CachedMonitorTex {
    tex: ID3D11Texture2D,
    ctx: ID3D11DeviceContext,
    width: u32,
    height: u32,
    _lease: crate::byte_budget::Lease,
}

pub(super) struct FollowRegionDriver<Tex> {
    cached_tex: Option<Tex>,
    last_crop: Option<(capture_readback::Region, pixels::Pixels)>,
}

impl<Tex> Default for FollowRegionDriver<Tex> {
    fn default() -> Self {
        Self {
            cached_tex: None,
            last_crop: None,
        }
    }
}

impl<Tex> FollowRegionDriver<Tex> {
    fn reset(&mut self) {
        self.cached_tex = None;
        self.last_crop = None;
    }

    pub(super) fn next(
        &mut self,
        area: capture_readback::Region,
        cancel: &AtomicBool,
        mut validate: impl FnMut() -> io::Result<()>,
        poll_fresh: impl FnOnce(bool, &mut Option<Tex>) -> io::Result<bool>,
        readback: impl FnOnce(&Tex, capture_readback::Region) -> io::Result<pixels::Pixels>,
    ) -> io::Result<pixels::Pixels> {
        if let Err(err) = check(cancel).and_then(|_| validate()) {
            self.reset();
            return Err(err);
        }
        let fresh = poll_fresh(self.cached_tex.is_none(), &mut self.cached_tex)
            .inspect_err(|_| self.reset())?;
        if !fresh {
            if let Some((cached_area, cached_px)) = &self.last_crop {
                if *cached_area == area {
                    let reused = cached_px.clone();
                    check(cancel)
                        .and_then(|_| validate())
                        .inspect_err(|_| self.reset())?;
                    return Ok(reused);
                }
            } else {
                self.reset();
                return Err(failed("missing initial recording frame"));
            }
        }
        let Some(tex) = self.cached_tex.as_ref() else {
            self.reset();
            return Err(failed("missing cached monitor texture"));
        };
        let px = readback(tex, area).inspect_err(|_| self.reset())?;
        check(cancel)
            .and_then(|_| validate())
            .inspect_err(|_| self.reset())?;
        self.last_crop = Some((area, px.clone()));
        Ok(px)
    }
}

fn alloc_cached_tex(
    ctx: &ID3D11DeviceContext,
    wgc_tex: &ID3D11Texture2D,
    cached: &mut Option<CachedMonitorTex>,
) -> io::Result<()> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { wgc_tex.GetDesc(&mut desc) };
    if cached
        .as_ref()
        .is_none_or(|c| c.width != desc.Width || c.height != desc.Height)
    {
        *cached = None;
        let bytes = crate::viewport::checked_image_bytes(desc.Width, desc.Height)
            .ok_or_else(|| failed("monitor texture size overflow"))?;
        let lease = pixels::reserve(bytes)
            .ok_or_else(|| failed("monitor cache texture budget exhausted"))?;
        let dev = unsafe { wgc_tex.GetDevice() }.map_err(failed)?;
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: 0,
            CPUAccessFlags: 0,
            MiscFlags: 0,
            ..desc
        };
        let mut dst = None;
        unsafe { dev.CreateTexture2D(&tex_desc, None, Some(&mut dst)) }.map_err(failed)?;
        let tex = dst.ok_or_else(|| failed("failed creating cached monitor texture"))?;
        *cached = Some(CachedMonitorTex {
            tex,
            ctx: ctx.clone(),
            width: desc.Width,
            height: desc.Height,
            _lease: lease,
        });
    }
    let c = cached.as_ref().unwrap();
    unsafe {
        ctx.CopyResource(&c.tex, wgc_tex);
        ctx.Flush();
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct FollowRegion {
    driver: FollowRegionDriver<CachedMonitorTex>,
}

impl FollowRegion {
    pub(super) fn frame_at(
        &mut self,
        target: &capture_target::Target,
        stream: &mut stream::PersistentWgc,
        dynamic_origin: [i32; 2],
        cancel: &AtomicBool,
    ) -> io::Result<pixels::Pixels> {
        let area = match target.dynamic_region(dynamic_origin) {
            Ok(area) => area,
            Err(error) => {
                self.driver.reset();
                return Err(failed(error));
            }
        };
        let pixels = self.driver.next(
            area,
            cancel,
            || target.validate().map_err(failed),
            |wait_initial, cached| {
                let Some(wgc_frame) = stream.take_latest(wait_initial, cancel)? else {
                    return Ok(false);
                };
                let item_size = stream.size();
                stream.read_frame(&wgc_frame, |ctx, wgc_tex, content| {
                    if !same_size(item_size, content) {
                        return Err(failed("recording target changed"));
                    }
                    alloc_cached_tex(ctx, wgc_tex, cached)
                })?;
                drop(wgc_frame);
                Ok(true)
            },
            |cached, r| {
                let sdr =
                    unsafe { capture_readback::sdr::region(&cached.ctx, &cached.tex, r, cancel) }
                        .map_err(failed)?;
                if (sdr.width, sdr.height) != (r.width, r.height) {
                    return Err(failed("recording target changed"));
                }
                Ok(sdr.pixels)
            },
        )?;
        stream
            .validate_delivery()
            .inspect_err(|_| self.driver.reset())?;
        Ok(pixels)
    }
}

#[cfg(test)]
#[path = "record_follow_region_tests.rs"]
mod record_follow_region_tests;
