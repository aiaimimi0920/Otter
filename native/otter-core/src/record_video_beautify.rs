//! Single-bake video beautify backdrop canvas with 6 named presets, rounded-corner alpha mask,
//! drop shadow, aspect-ratio framing, and zero-allocation per-frame composition.
use crate::{
    beautify_backdrop::Backdrop,
    byte_budget::Lease,
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
    wave3_prefs::VideoAspectRatio,
    window_corner_mask::apply_rounded_corner_alpha,
};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

pub const MAX_VIDEO_BEAUTIFY_PRESETS: u8 = 6;
pub const VIDEO_BEAUTIFY_SWATCHES: [[u8; 3]; 6] = [
    [100, 116, 139], // 0: Adaptive frosted
    [255, 126, 95],  // 1: Sunset
    [241, 245, 249], // 2: Clean Doc
    [15, 23, 42],    // 3: Obsidian
    [67, 56, 202],   // 4: Aurora
    [20, 28, 36],    // 5: Signal Dark
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoBeautifyConfig {
    pub enabled: bool,
    pub preset: u8,
    pub aspect_ratio: VideoAspectRatio,
    pub corner_radius: u16,
    pub padding: u16,
    pub shadow: u8,
    pub smooth_cursor: bool,
}

impl Default for VideoBeautifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: 0,
            aspect_ratio: VideoAspectRatio::Original,
            corner_radius: 14,
            padding: 32,
            shadow: 65,
            smooth_cursor: true,
        }
    }
}

impl VideoBeautifyConfig {
    pub fn sanitized(mut self) -> Self {
        self.preset = self.preset.min(MAX_VIDEO_BEAUTIFY_PRESETS - 1);
        self.corner_radius = self.corner_radius.min(48);
        self.padding = self.padding.min(120);
        self.shadow = self.shadow.min(100);
        self
    }

    pub fn preset_gradient(preset: u8) -> ([u8; 3], [u8; 3]) {
        match preset.min(MAX_VIDEO_BEAUTIFY_PRESETS - 1) {
            0 => ([32, 41, 56], [51, 65, 85]),
            1 => ([255, 126, 95], [254, 180, 123]),
            2 => ([248, 250, 252], [226, 232, 240]),
            3 => ([11, 15, 23], [24, 32, 44]),
            4 => ([30, 27, 75], [15, 118, 110]),
            _ => ([9, 12, 17], [30, 41, 59]),
        }
    }
}

/// Compute `[out_w, out_h, inner_x, inner_y, inner_w, inner_h]` for video beautify framing.
pub fn compute_layout(src: [u32; 2], cfg: VideoBeautifyConfig, align_even: bool) -> [u32; 6] {
    let (sw, sh) = (src[0].max(1), src[1].max(1));
    if !cfg.enabled {
        let ew = if align_even { (sw + 1) & !1 } else { sw };
        let eh = if align_even { (sh + 1) & !1 } else { sh };
        return [ew, eh, 0, 0, sw, sh];
    }
    let cfg = cfg.sanitized();
    let pad = u32::from(cfg.padding);
    let mut ow = sw.saturating_add(pad * 2);
    let mut oh = sh.saturating_add(pad * 2);
    if let Some((rw, rh)) = cfg.aspect_ratio.ratio() {
        let lhs = u64::from(ow) * u64::from(rh);
        let rhs = u64::from(oh) * u64::from(rw);
        if lhs < rhs {
            ow = ((u64::from(oh) * u64::from(rw)).div_ceil(u64::from(rh))) as u32;
        } else if lhs > rhs {
            oh = ((u64::from(ow) * u64::from(rh)).div_ceil(u64::from(rw))) as u32;
        }
    }
    if align_even {
        ow = (ow + 1) & !1;
        oh = (oh + 1) & !1;
    }
    // Scale the entire composition, not just the canvas. Keeping the original
    // viewport after fitting a portrait frame can exceed the budget or clip odd widths.
    let max_px = 3840u64 * 2160u64;
    let (mut vw, mut vh) = (sw, sh);
    if u64::from(ow) * u64::from(oh) > max_px {
        let s = ((max_px as f64) / (u64::from(ow) * u64::from(oh)) as f64).sqrt();
        let fit = |n: u32| ((n as f64 * s).floor() as u32).max(1);
        ow = fit(ow);
        oh = fit(oh);
        if align_even {
            ow = (ow & !1).max(2);
            oh = (oh & !1).max(2);
        }
        vw = fit(sw).min(ow);
        vh = fit(sh).min(oh);
    }
    [ow, oh, (ow - vw) / 2, (oh - vh) / 2, vw, vh]
}

pub fn output_dimensions(src: [u32; 2], cfg: VideoBeautifyConfig, align_even: bool) -> [u32; 2] {
    let l = compute_layout(src, cfg, align_even);
    [l[0], l[1]]
}

/// Pre-baked static backdrop + outer drop shadow + inner rounded-corner alpha mask.
/// Allocated once per export/preview configuration via `otter_core::pixels::reserve`.
pub struct BakedVideoBackdrop {
    pub out_size: [u32; 2],
    pub inner_rect: [u32; 4], // [vx, vy, vw, vh]
    backdrop: Pixels,
    inner_mask: Vec<u8>,
    _mask_lease: Lease,
}

impl BakedVideoBackdrop {
    pub fn bake(
        first_frame: Option<(&Pixels, [u32; 2])>,
        src_size: [u32; 2],
        cfg: VideoBeautifyConfig,
        align_even: bool,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        let cfg = cfg.sanitized();
        let [ow, oh, vx, vy, vw, vh] = compute_layout(src_size, cfg, align_even);
        let out_bytes =
            checked_image_bytes(ow, oh).ok_or_else(|| io::Error::other("beautify output limit"))?;
        let mut bd_lease = pixels::reserve(out_bytes)
            .ok_or_else(|| io::Error::other("beautify backdrop budget"))?;
        let mut bg = Vec::new();
        bg.try_reserve_exact(out_bytes)
            .map_err(|_| io::Error::other("beautify alloc"))?;
        if !bd_lease.grow_to(bg.capacity()) {
            return Err(io::Error::other("beautify backdrop budget"));
        }
        bg.resize(out_bytes, 255);

        // Adaptive frosted backdrop for preset 0 when first frame is available.
        let adaptive = if cfg.enabled && cfg.preset == 0 {
            first_frame.and_then(|(px, sz)| {
                Backdrop::prepare_atomic(px, (sz[0], sz[1]), (ow, oh), cancel).ok()
            })
        } else {
            None
        };
        let (c0, c1) = VideoBeautifyConfig::preset_gradient(cfg.preset);
        for y in 0..oh {
            if cancel.load(Ordering::Acquire) {
                return Err(io::Error::other("beautify cancelled"));
            }
            let ty = if oh > 1 {
                y as f32 / (oh - 1) as f32
            } else {
                0.0
            };
            for x in 0..ow {
                let rgb = if let Some(ad) = &adaptive {
                    ad.sample_rgb(x, y, (ow, oh))
                } else {
                    let tx = if ow > 1 {
                        x as f32 / (ow - 1) as f32
                    } else {
                        0.0
                    };
                    let t = (tx * 0.55 + ty * 0.45).clamp(0.0, 1.0);
                    [
                        (c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * t).round() as u8,
                        (c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * t).round() as u8,
                        (c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * t).round() as u8,
                    ]
                };
                let off = (y as usize * ow as usize + x as usize) * 4;
                bg[off] = rgb[2];
                bg[off + 1] = rgb[1];
                bg[off + 2] = rgb[0];
                bg[off + 3] = 255;
            }
        }
        // Bake soft drop shadow outside the inner rounded viewport.
        if cfg.enabled && cfg.shadow > 0 {
            bake_drop_shadow(
                &mut bg,
                [ow, oh],
                [vx, vy, vw, vh],
                cfg.corner_radius,
                cfg.shadow,
            );
        }
        // Pre-bake antialiased rounded-corner alpha mask once.
        let mask_bytes = (vw as usize).saturating_mul(vh as usize);
        let mask_lease =
            pixels::reserve(mask_bytes).ok_or_else(|| io::Error::other("beautify mask budget"))?;
        let mut inner_mask = vec![255u8; mask_bytes];
        if cfg.enabled && cfg.corner_radius > 0 {
            let rgba_len = checked_image_bytes(vw, vh)
                .ok_or_else(|| io::Error::other("beautify mask size"))?;
            let _tmp_lease = pixels::reserve(rgba_len)
                .ok_or_else(|| io::Error::other("beautify mask temp budget"))?;
            let mut tmp = vec![255u8; rgba_len];
            apply_rounded_corner_alpha(&mut tmp, vw, vh, f32::from(cfg.corner_radius));
            for (dst, px) in inner_mask.iter_mut().zip(tmp.chunks_exact(4)) {
                *dst = px[3];
            }
        }
        Ok(Self {
            out_size: [ow, oh],
            inner_rect: [vx, vy, vw, vh],
            backdrop: Pixels::from_reserved(bg, bd_lease),
            inner_mask,
            _mask_lease: mask_lease,
        })
    }

    /// Blit `inner_bgra` (`vw * vh * 4`) onto the pre-baked backdrop inside `out_bgra` (`ow * oh * 4`).
    pub fn compose_frame(&self, inner_bgra: &[u8], out_bgra: &mut [u8]) {
        let [ow, oh] = [self.out_size[0] as usize, self.out_size[1] as usize];
        let [vx, vy, vw, vh] = self.inner_rect.map(|v| v as usize);
        if out_bgra.len() != ow * oh * 4 || inner_bgra.len() != vw * vh * 4 {
            return;
        }
        out_bgra.copy_from_slice(&self.backdrop);
        let dst_stride = ow * 4;
        let src_stride = vw * 4;
        for row in 0..vh {
            let src_row = &inner_bgra[row * src_stride..(row + 1) * src_stride];
            let dst_off = (vy + row) * dst_stride + vx * 4;
            let dst_row = &mut out_bgra[dst_off..dst_off + src_stride];
            let mask_row = &self.inner_mask[row * vw..(row + 1) * vw];
            for (x, &a) in mask_row.iter().enumerate() {
                let i = x * 4;
                if a == 255 {
                    dst_row[i..i + 3].copy_from_slice(&src_row[i..i + 3]);
                    dst_row[i + 3] = 255;
                } else if a > 0 {
                    let ai = u16::from(a);
                    let inv = 255 - ai;
                    for c in 0..3 {
                        let v = (u16::from(src_row[i + c]) * ai
                            + u16::from(dst_row[i + c]) * inv
                            + 127)
                            / 255;
                        dst_row[i + c] = v as u8;
                    }
                    dst_row[i + 3] = 255;
                }
            }
        }
    }
}

fn bake_drop_shadow(bg: &mut [u8], out_size: [u32; 2], inner: [u32; 4], radius: u16, shadow: u8) {
    let [ow, oh] = [out_size[0] as usize, out_size[1] as usize];
    let [vx, vy, vw, vh] = inner.map(|v| v as f32);
    let r = f32::from(radius).min(vw.min(vh) * 0.5);
    let spread = 8.0 + f32::from(shadow) * 0.24;
    let peak = (f32::from(shadow) / 100.0) * 0.45;
    let offset_y = 4.0 + f32::from(shadow) * 0.08;
    let x0 = (vx - spread).floor().max(0.0) as usize;
    let y0 = (vy + offset_y - spread).floor().max(0.0) as usize;
    let x1 = (vx + vw + spread).ceil().min(ow as f32) as usize;
    let y1 = (vy + vh + offset_y + spread).ceil().min(oh as f32) as usize;
    let (cx, cy, hw, hh) = (
        vx + vw * 0.5,
        vy + vh * 0.5 + offset_y,
        vw * 0.5 - r,
        vh * 0.5 - r,
    );
    for y in y0..y1 {
        for x in x0..x1 {
            let px = (x as f32 + 0.5 - cx).abs() - hw;
            let py = (y as f32 + 0.5 - cy).abs() - hh;
            let ox = px.max(0.0);
            let oy = py.max(0.0);
            let dist = (ox * ox + oy * oy).sqrt() + px.max(py).min(0.0) - r;
            if dist <= 0.0 || dist >= spread {
                continue;
            }
            let atten = (1.0 - dist / spread).powi(2) * peak;
            let keep = 1.0 - atten;
            let off = (y * ow + x) * 4;
            for ch in &mut bg[off..off + 3] {
                *ch = (*ch as f32 * keep).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
#[path = "record_video_beautify_tests.rs"]
mod tests;
