//! Separable 1D fixed-point Q10 and direct 1:1 row sampler for sub-millisecond scaled strip preview.
use crate::{
    image_projection::{Projection, Sampling},
    raster_strip_sample::StripView,
    viewport::checked_image_bytes,
};

#[derive(Clone, Copy)]
pub(crate) struct Tap {
    pub i0: usize,
    pub i1: usize,
    pub w0: u32,
    pub w1: u32,
}

pub(crate) struct LayerPlan<'a> {
    pixels: &'a [u8],
    stride: usize,
    size: (u32, u32),
    direct: Option<(u32, u32)>,
    region: Option<Projection>,
    pub x_taps: Vec<Option<Tap>>,
}

impl<'a> LayerPlan<'a> {
    pub fn base(
        pixels: &'a [u8],
        size: (u32, u32),
        vis: StripView,
        vx_lut: &[Option<u32>],
    ) -> Self {
        Self::new(
            pixels,
            size,
            vis.direct_offset(size),
            vis.sampling(),
            vx_lut,
        )
    }

    pub fn annotations(
        pixels: &'a [u8],
        size: (u32, u32),
        vis: StripView,
        vx_lut: &[Option<u32>],
    ) -> Self {
        let direct = (size == vis.size
            && (vis.frame.width, vis.frame.height) == (size.0 as f64, size.1 as f64))
            .then_some((0, 0));
        let m = vis.annotation_mapping(size);
        let samp = Projection::clipped(m.source, m.target, size).unwrap_or(Sampling::Empty);
        Self::new(pixels, size, direct, samp, vx_lut)
    }

    fn new(
        pixels: &'a [u8],
        size: (u32, u32),
        direct: Option<(u32, u32)>,
        sampling: Sampling,
        vx_lut: &[Option<u32>],
    ) -> Self {
        let valid =
            checked_image_bytes(size.0, size.1) == Some(pixels.len()) && size.0 > 0 && size.1 > 0;
        let stride = size.0 as usize * 4;
        let region = match sampling {
            Sampling::Region(r) if valid && direct.is_none() => Some(r),
            _ => None,
        };
        let direct = direct.filter(|_| valid);
        let x_taps = vx_lut
            .iter()
            .map(|v| {
                let x = (*v)?;
                if let Some((ox, _)) = direct {
                    let off = (ox + x).min(size.0 - 1) as usize * 4;
                    Some(Tap {
                        i0: off,
                        i1: off,
                        w0: 1024,
                        w1: 0,
                    })
                } else {
                    let r = region?;
                    Some(build_tap(
                        x,
                        r.target.x,
                        r.target.width,
                        r.source.x,
                        r.source.width,
                        size.0,
                        4,
                    ))
                }
            })
            .collect();
        Self {
            pixels,
            stride,
            size,
            direct,
            region,
            x_taps,
        }
    }

    pub fn y_tap(&self, vy: u32) -> Option<Tap> {
        if let Some((_, oy)) = self.direct {
            let off = (oy + vy).min(self.size.1 - 1) as usize * self.stride;
            Some(Tap {
                i0: off,
                i1: off,
                w0: 1024,
                w1: 0,
            })
        } else {
            let r = self.region?;
            Some(build_tap(
                vy,
                r.target.y,
                r.target.height,
                r.source.y,
                r.source.height,
                self.size.1,
                self.stride,
            ))
        }
    }

    #[inline]
    pub fn sample(&self, xt: Tap, yt: Tap) -> [u8; 4] {
        if self.direct.is_some() {
            let off = yt.i0 + xt.i0;
            return [
                self.pixels[off],
                self.pixels[off + 1],
                self.pixels[off + 2],
                self.pixels[off + 3],
            ];
        }
        let (r00, r10) = (yt.i0 + xt.i0, yt.i0 + xt.i1);
        let (r01, r11) = (yt.i1 + xt.i0, yt.i1 + xt.i1);
        let mut out = [0u8; 4];
        for ch in 0..4 {
            let top =
                u32::from(self.pixels[r00 + ch]) * xt.w0 + u32::from(self.pixels[r10 + ch]) * xt.w1;
            let bot =
                u32::from(self.pixels[r01 + ch]) * xt.w0 + u32::from(self.pixels[r11 + ch]) * xt.w1;
            out[ch] = ((top * yt.w0 + bot * yt.w1 + 524_288) >> 20).min(255) as u8;
        }
        out
    }
}

fn build_tap(v: u32, start: f64, len: f64, src: f64, span: f64, limit: u32, step: usize) -> Tap {
    let lo = (v as f64).max(start);
    let hi = (v as f64 + 1.0).min(start + len);
    let cov = (hi - lo).max(0.0);
    let c = (src + ((lo + hi) * 0.5 - start) * span / len - 0.5).clamp(0.0, limit as f64 - 1.0);
    let (i0, f) = (c.floor() as u32, c.fract());
    Tap {
        i0: i0 as usize * step,
        i1: (i0 + 1).min(limit - 1) as usize * step,
        w0: ((1.0 - f) * cov * 1024.0).round() as u32,
        w1: (f * cov * 1024.0).round() as u32,
    }
}

#[inline]
pub(crate) fn blend_over(dst: &mut [u8; 4], ov: [u8; 4]) {
    if ov[3] == 255 {
        *dst = ov;
    } else if ov[3] > 0 {
        let keep = 255 - u32::from(ov[3]);
        for ch in 0..4 {
            dst[ch] = (u32::from(ov[ch]) + (u32::from(dst[ch]) * keep + 127) / 255).min(255) as u8;
        }
    }
}

#[inline]
pub(crate) fn composite_checker(px: &mut [u8; 4], dx: u32, dy: u32) {
    let bg = if ((dx / 8) + (dy / 8)).is_multiple_of(2) {
        208
    } else {
        168
    };
    let keep = 255 - u32::from(px[3]);
    for ch in &mut px[..3] {
        *ch = (u32::from(*ch) + (bg * keep + 127) / 255).min(255) as u8;
    }
    px[3] = 255;
}

#[inline]
pub(crate) fn valid_strided_row(
    dst_len: usize,
    dst_stride: usize,
    (dw, dh): (u32, u32),
) -> Option<usize> {
    let row_bytes = (dw as usize).checked_mul(4)?;
    let last_off = (dh as usize).checked_sub(1)?.checked_mul(dst_stride)?;
    (dw > 0 && dh > 0 && dst_stride >= row_bytes && last_off.checked_add(row_bytes)? <= dst_len)
        .then_some(row_bytes)
}

#[inline]
pub(crate) fn sample_composed(
    base: &LayerPlan<'_>,
    base_y: Option<Tap>,
    ann: Option<&LayerPlan<'_>>,
    ann_y: Option<Tap>,
    idx: usize,
) -> [u8; 4] {
    let mut p = base.x_taps[idx]
        .zip(base_y)
        .map_or([0; 4], |(xt, yt)| base.sample(xt, yt));
    if let (Some(ap), Some(ayt)) = (ann, ann_y) {
        if let Some(axt) = ap.x_taps[idx] {
            blend_over(&mut p, ap.sample(axt, ayt));
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use crate::{
        crop_geometry::Rect,
        raster_strip::{render_preview_into, Axis, PreviewOp},
        raster_strip_sample::StripView,
    };

    #[test]
    fn four_k_separable_preview_renders_fast_and_preserves_opaque_interior() {
        let src = [0xE8u8, 0xEC, 0xF0, 0xFF].repeat(3840 * 2160);
        let frame = Rect {
            x: 0.0,
            y: 0.0,
            width: 3840.0,
            height: 2160.0,
        };
        let vis = StripView::new(frame, (3840, 2160), None).unwrap();
        assert_eq!(vis.direct_offset((3840, 2160)), Some((0, 0)));
        let mut dst = vec![0u8; 720 * 405 * 4];
        let op = PreviewOp::Cut {
            axis: Axis::Horizontal,
            start: 400,
            end: 900,
            seam_hint: true,
        };
        let t0 = std::time::Instant::now();
        for _ in 0..20 {
            render_preview_into((&src, (3840, 2160)), None, vis, op, &mut dst, (720, 405));
        }
        let elapsed = t0.elapsed();
        println!(
            "4k->720x405 preview avg={:?}/frame (20 frames={elapsed:?})",
            elapsed / 20
        );
        assert!(elapsed < std::time::Duration::from_secs(2));
        let mid = (200 * 720 + 360) * 4;
        assert_eq!(&dst[mid..mid + 4], &[0xE8, 0xEC, 0xF0, 0xFF]);
    }
}
