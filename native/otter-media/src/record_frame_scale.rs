//! Lease-budgeted opaque BGRA area-average downsampler for `75%` / `50%` export.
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
    [sw, sh]: [u32; 2],
    dst: &[u8],
    [dw, dh]: [u32; 2],
) -> io::Result<(usize, usize, usize, usize)> {
    let (swu, shu, dwu, dhu) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let expected_src = swu.checked_mul(shu).and_then(|n| n.checked_mul(4));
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
    [sw, sh]: [u32; 2],
    dst: &mut [u8],
    [dw, dh]: [u32; 2],
    stop: &AtomicBool,
) -> io::Result<()> {
    let (swu, _, dwu, dhu) = validate_buffers(src, [sw, sh], dst, [dw, dh])?;
    if [sw, sh] == [dw, dh] {
        cancelled(stop)?;
        for (spx, dpx) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            if spx[3] != 255 {
                return Err(io::Error::other("unexpected translucent recording"));
            }
            dpx[0] = spx[0];
            dpx[1] = spx[1];
            dpx[2] = spx[2];
            dpx[3] = 255;
        }
        return Ok(());
    }
    let src_stride = swu * 4;
    // Integer overlap in target-pixel units: a boundary pixel only contributes its covered fraction.
    let overlap =
        |pos: u64, step: u64, lo: u64, hi: u64| ((pos + 1) * step).min(hi) - (pos * step).max(lo);
    let total = u128::from(sw) * u128::from(sh);
    let [sw, sh, dw, dh] = [sw, sh, dw, dh].map(u64::from);
    for dy in 0..dhu {
        cancelled(stop)?;
        let (lo_y, hi_y) = (dy as u64 * sh, (dy as u64 + 1) * sh);
        let dst_row = &mut dst[dy * dwu * 4..(dy + 1) * dwu * 4];
        for (dx, out) in dst_row.chunks_exact_mut(4).enumerate() {
            let (lo_x, hi_x) = (dx as u64 * sw, (dx as u64 + 1) * sw);
            let mut sum = [0u128; 3];
            for sy in lo_y / dh..hi_y.div_ceil(dh) {
                let offset = sy as usize * src_stride;
                let row = &src[offset..offset + src_stride];
                let wy = overlap(sy, dh, lo_y, hi_y);
                for sx in lo_x / dw..hi_x.div_ceil(dw) {
                    let off = sx as usize * 4;
                    if row[off + 3] != 255 {
                        return Err(io::Error::other("unexpected translucent recording"));
                    }
                    let weight = u128::from(overlap(sx, dw, lo_x, hi_x)) * u128::from(wy);
                    for c in 0..3 {
                        sum[c] += u128::from(row[off + c]) * weight;
                    }
                }
            }
            for c in 0..3 {
                out[c] = ((sum[c] + total / 2) / total) as u8;
            }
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
