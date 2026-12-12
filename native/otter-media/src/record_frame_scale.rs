//! Lease-budgeted recording conversion and area averaging into opaque BGRA.
use crate::pixels::{self, Pixels};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

fn cancelled(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(io::Error::other("recording scale cancelled"))
    } else {
        Ok(())
    }
}

pub fn even_scaled_size([w, h]: [u32; 2], percent: u32) -> io::Result<[u32; 2]> {
    if w == 0 || h == 0 || !(10..=100).contains(&percent) {
        return Err(io::Error::other("invalid scale geometry"));
    }
    if percent == 100 {
        return Ok([w, h]);
    }
    let scale = |v: u32| (((u64::from(v) * u64::from(percent) / 100) as u32) & !1).max(2);
    Ok([scale(w), scale(h)])
}

pub fn scale_opaque_bgra(
    src: &[u8],
    src_size: [u32; 2],
    dst_size: [u32; 2],
    stop: &AtomicBool,
) -> io::Result<Pixels> {
    let [dw, dh] = dst_size;
    let out_len = usize::try_from(dw)
        .ok()
        .and_then(|w| usize::try_from(dh).ok()?.checked_mul(w)?.checked_mul(4))
        .filter(|&n| n > 0)
        .ok_or_else(|| io::Error::other("invalid target scale size"))?;
    let lease = pixels::reserve(out_len).ok_or_else(|| io::Error::other("scale pixel budget"))?;
    let mut dst = vec![0u8; out_len];
    scale_into(src, src_size, &mut dst, dst_size, stop)?;
    Ok(Pixels::from_reserved(dst, lease))
}

fn validate_buffers(
    src: &[u8],
    channels: usize,
    [sw, sh]: [u32; 2],
    dst: &[u8],
    [dw, dh]: [u32; 2],
) -> io::Result<(usize, usize, usize, usize)> {
    let (swu, shu, dwu, dhu) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let expected_src = swu.checked_mul(shu).and_then(|n| n.checked_mul(channels));
    let expected_dst = dwu.checked_mul(dhu).and_then(|n| n.checked_mul(4));
    if swu == 0
        || shu == 0
        || dwu == 0
        || dhu == 0
        || expected_src != Some(src.len())
        || expected_dst != Some(dst.len())
    {
        return Err(io::Error::other("invalid frame scale geometry"));
    }
    Ok((swu, shu, dwu, dhu))
}

pub fn scale_into(
    src: &[u8],
    src_size: [u32; 2],
    dst: &mut [u8],
    dst_size: [u32; 2],
    stop: &AtomicBool,
) -> io::Result<()> {
    scale::<4, false>(src, src_size, dst, dst_size, stop)
}

/// Consume a decoded WebP canvas directly. Scaling and channel reordering
/// commute for opaque pixels, so no full-size BGRA staging buffer is needed.
pub fn decode_scaled_bgra(
    src: &[u8],
    src_size: [u32; 2],
    channels: usize,
    dst_size: [u32; 2],
    dst: &mut [u8],
    stop: &AtomicBool,
) -> io::Result<()> {
    match channels {
        3 => scale::<3, true>(src, src_size, dst, dst_size, stop),
        4 => scale::<4, true>(src, src_size, dst, dst_size, stop),
        _ => Err(io::Error::other("invalid recording channels")),
    }
}

fn scale<const CHANNELS: usize, const RGB: bool>(
    src: &[u8],
    [sw, sh]: [u32; 2],
    dst: &mut [u8],
    [dw, dh]: [u32; 2],
    stop: &AtomicBool,
) -> io::Result<()> {
    let (swu, shu, dwu, dhu) = validate_buffers(src, CHANNELS, [sw, sh], dst, [dw, dh])?;
    cancelled(stop)?;
    let src_stride = swu * CHANNELS;
    let original = [sw, sh] == [dw, dh];
    // The original-size RGB conversion checks alpha one row at a time.
    // Scaling must validate every source pixel, including those not copied verbatim.
    if CHANNELS == 4 && !(RGB && original) {
        for row in src.chunks_exact(src_stride) {
            cancelled(stop)?;
            if !otter_core::anim_quantize::opaque_bgra(row) {
                return Err(io::Error::other("unexpected translucent recording"));
            }
        }
    }
    let channel = |c: usize| if RGB { 2 - c } else { c };
    if original {
        if !RGB {
            dst.copy_from_slice(src);
            return Ok(());
        }
        for (row, output) in src
            .chunks_exact(src_stride)
            .zip(dst.chunks_exact_mut(dwu * 4))
        {
            cancelled(stop)?;
            // Accumulate alpha during the shuffle. The private row is discarded on error.
            let mut alpha = 255;
            for (p, out) in row.chunks_exact(CHANNELS).zip(output.chunks_exact_mut(4)) {
                if CHANNELS == 4 {
                    alpha &= p[3];
                }
                out.copy_from_slice(&[p[2], p[1], p[0], 255]);
            }
            if alpha != 255 {
                return Err(io::Error::other("unexpected translucent recording"));
            }
        }
        return Ok(());
    }
    // Fast path for the 50% export preset (exact 2x2 box filter): zero divisions, auto-vectorized shifts.
    if swu == dwu * 2 && shu == dhu * 2 {
        for dy in 0..dhu {
            cancelled(stop)?;
            let r0 = &src[(dy * 2) * src_stride..(dy * 2 + 1) * src_stride];
            let r1 = &src[(dy * 2 + 1) * src_stride..(dy * 2 + 2) * src_stride];
            let dst_row = &mut dst[dy * dwu * 4..(dy + 1) * dwu * 4];
            for ((top, bot), out) in r0
                .chunks_exact(2 * CHANNELS)
                .zip(r1.chunks_exact(2 * CHANNELS))
                .zip(dst_row.chunks_exact_mut(4))
            {
                for c in 0..3 {
                    let sum = u32::from(top[c])
                        + u32::from(top[c + CHANNELS])
                        + u32::from(bot[c])
                        + u32::from(bot[c + CHANNELS]);
                    out[channel(c)] = ((sum + 2) >> 2) as u8;
                }
                out[3] = 255;
            }
        }
        return Ok(());
    }
    // Integer overlap in target-pixel units: precompute X intervals and weights once per frame
    // and use u64 division (avoiding software 128-bit division on millions of pixels).
    let overlap =
        |pos: u64, step: u64, lo: u64, hi: u64| ((pos + 1) * step).min(hi) - (pos * step).max(lo);
    let [sw64, sh64, dw64, dh64] = [sw, sh, dw, dh].map(u64::from);
    let total = sw64 * sh64;
    let half = total / 2;
    let mut x_ranges = Vec::with_capacity(dwu);
    let mut x_weights = Vec::with_capacity(swu + dwu);
    for dx in 0..dwu {
        let (lo_x, hi_x) = (dx as u64 * sw64, (dx as u64 + 1) * sw64);
        let sx_start = (lo_x / dw64) as usize;
        let sx_end = hi_x.div_ceil(dw64) as usize;
        let w_start = x_weights.len();
        for sx in sx_start..sx_end {
            x_weights.push(overlap(sx as u64, dw64, lo_x, hi_x));
        }
        x_ranges.push((sx_start, w_start, sx_end - sx_start));
    }
    for dy in 0..dhu {
        cancelled(stop)?;
        let (lo_y, hi_y) = (dy as u64 * sh64, (dy as u64 + 1) * sh64);
        let sy_start = lo_y / dh64;
        let sy_end = hi_y.div_ceil(dh64);
        let dst_row = &mut dst[dy * dwu * 4..(dy + 1) * dwu * 4];
        for (&(sx_start, w_start, count), out) in x_ranges.iter().zip(dst_row.chunks_exact_mut(4)) {
            let wx_slice = &x_weights[w_start..w_start + count];
            let mut sum = [0u64; 3];
            for sy in sy_start..sy_end {
                let row =
                    &src[sy as usize * src_stride + sx_start * CHANNELS..][..count * CHANNELS];
                let wy = overlap(sy, dh64, lo_y, hi_y);
                for (px, &wx) in row.chunks_exact(CHANNELS).zip(wx_slice) {
                    let weight = wx * wy;
                    sum[0] += u64::from(px[0]) * weight;
                    sum[1] += u64::from(px[1]) * weight;
                    sum[2] += u64::from(px[2]) * weight;
                }
            }
            out[channel(0)] = ((sum[0] + half) / total) as u8;
            out[1] = ((sum[1] + half) / total) as u8;
            out[channel(2)] = ((sum[2] + half) / total) as u8;
            out[3] = 255;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::anim_quantize::opaque_bgra;

    #[test]
    fn decoded_rgb_and_rgba_match_staged_bgra_for_original_half_and_fractional_boxes() {
        let stop = AtomicBool::new(false);
        for (size, target) in [
            ([8, 4], [8, 4]),
            ([8, 4], [4, 2]),
            ([7, 5], [4, 2]),
            ([1, 3], [2, 2]),
        ] {
            let mut bgra = Vec::new();
            for i in 0..size[0] * size[1] {
                bgra.extend_from_slice(&[(i * 17) as u8, (i * 41) as u8, (255 - i) as u8, 255]);
            }
            let expected = scale_opaque_bgra(&bgra, size, target, &stop).unwrap();
            for channels in [3, 4] {
                let mut raw = Vec::new();
                for p in bgra.chunks_exact(4) {
                    raw.extend_from_slice(&[p[2], p[1], p[0], 255][..channels]);
                }
                let mut out = vec![0; expected.len()];
                decode_scaled_bgra(&raw, size, channels, target, &mut out, &stop).unwrap();
                assert_eq!(&out[..], &*expected, "{size:?} -> {target:?}, {channels}");
                if channels == 4 {
                    *raw.last_mut().unwrap() = 254;
                    assert!(
                        decode_scaled_bgra(&raw, size, channels, target, &mut out, &stop).is_err()
                    );
                }
            }
        }
    }

    #[test]
    fn decoded_frame_rejects_invalid_inputs_and_pre_cancel_without_writing() {
        for (bytes, channels, cancel) in
            [(12, 3, true), (11, 3, false), (17, 4, false), (8, 2, false)]
        {
            let mut out = [45; 4];
            let result = decode_scaled_bgra(
                &[255; 17][..bytes],
                [2, 2],
                channels,
                [1, 1],
                &mut out,
                &AtomicBool::new(cancel),
            );
            assert!(result.is_err());
            assert_eq!(out, [45; 4]);
        }
    }

    #[test]
    fn downsampler_averages_opaque_blocks_and_preserves_alpha_255() {
        let stop = AtomicBool::new(false);
        let mut src = Vec::with_capacity(8 * 8 * 4);
        for y in 0..8 {
            for x in 0..8 {
                let v = if x < 4 && y < 4 {
                    [10, 20, 30, 255]
                } else if x >= 4 && y < 4 {
                    [100, 120, 140, 255]
                } else {
                    [200, 210, 220, 255]
                };
                src.extend_from_slice(&v);
            }
        }
        let half = scale_opaque_bgra(&src, [8, 8], [4, 4], &stop).unwrap();
        assert_eq!(half.len(), 4 * 4 * 4);
        assert!(opaque_bgra(&half));
        assert_eq!(&half[..4], &[10, 20, 30, 255]);
        assert_eq!(&half[8..12], &[100, 120, 140, 255]);

        let odd = scale_opaque_bgra(&src, [8, 8], [6, 6], &stop).unwrap();
        assert_eq!(odd.len(), 6 * 6 * 4);
        assert!(opaque_bgra(&odd));
    }

    #[test]
    fn downsampler_rejects_cancel_translucent_and_invalid_dimensions() {
        let src = [40u8, 50, 60, 255].repeat(4 * 4);
        assert!(scale_opaque_bgra(&src, [4, 4], [2, 2], &AtomicBool::new(true)).is_err());
        assert!(scale_opaque_bgra(&src, [4, 4], [0, 2], &AtomicBool::new(false)).is_err());

        let mut bad = src.clone();
        bad[3] = 128;
        assert!(scale_opaque_bgra(&bad, [4, 4], [2, 2], &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn fractional_boxes_weight_impulse_at_a_shared_boundary() {
        let src = [0u8, 255, 0, 0]
            .into_iter()
            .flat_map(|v| [v, v, v, 255])
            .collect::<Vec<_>>();
        let out = scale_opaque_bgra(&src, [4, 1], [3, 1], &AtomicBool::new(false)).unwrap();
        assert_eq!(&*out, &[64, 64, 64, 255, 128, 128, 128, 255, 0, 0, 0, 255]);
        assert_eq!(
            even_scaled_size([u32::MAX, 2], 75).unwrap(),
            [3_221_225_470, 2]
        );
    }
}
