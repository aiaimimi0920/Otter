//! Image-space Gaussian blur computes only target regions/kernel neighborhoods, without windows or original-pixel mutation.
//! Premultiplied BGRA input/output with transparency outside images; workers may cancel at every row boundary.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};
#[path = "blur_scaled.rs"]
pub mod scaled;
pub use scaled::{region_scaled, spotlight_scaled};

#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurError {
    InvalidInput,
    BudgetExceeded,
    Cancelled,
}

pub(crate) fn allocate<T: Default + Clone>(
    count: usize,
) -> Result<(Vec<T>, crate::byte_budget::Lease), BlurError> {
    let bytes = count
        .checked_mul(std::mem::size_of::<T>())
        .ok_or(BlurError::BudgetExceeded)?;
    let mut lease = pixels::reserve(bytes).ok_or(BlurError::BudgetExceeded)?;
    let mut data = Vec::new();
    data.try_reserve_exact(count)
        .map_err(|_| BlurError::BudgetExceeded)?;
    let capacity = data
        .capacity()
        .checked_mul(std::mem::size_of::<T>())
        .ok_or(BlurError::BudgetExceeded)?;
    if !lease.grow_to(capacity) {
        return Err(BlurError::BudgetExceeded);
    }
    data.resize(count, T::default());
    Ok((data, lease))
}

/// sigma is standard deviation in image pixels; integer-compatible entry truncates kernels to +/-3 sigma.
/// Two 1D convolutions preserve floating-point intermediates, avoiding extra quantization seams from chunked computation.
pub fn region(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: u8,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    region_precise(source, size, area, sigma as f32, cancelled)
}

/// Preserve fractional standard deviation from scaling; integer entry shares the algorithm with ceiling kernel radius.
pub fn region_precise(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: f32,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    if !sigma.is_finite() || !(1.0..=64.0).contains(&sigma) {
        return Err(BlurError::InvalidInput);
    }
    region_axes(source, size, area, (sigma, sigma), false, cancelled)
}

fn region_axes(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: (f32, f32),
    spotlight: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    let (width, height) = size;
    let count = checked_image_bytes(area.width, area.height).ok_or(BlurError::InvalidInput)?;
    if checked_image_bytes(width, height) != Some(source.len())
        || area.x.checked_add(area.width).is_none_or(|end| end > width)
        || area
            .y
            .checked_add(area.height)
            .is_none_or(|end| end > height)
    {
        return Err(BlurError::InvalidInput);
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    let horizontal_kernel = scaled::Kernel::new(sigma.0)?;
    let separate_vertical = (sigma.0 != sigma.1)
        .then(|| scaled::Kernel::new(sigma.1))
        .transpose()?;
    let vertical_kernel = separate_vertical.as_ref().unwrap_or(&horizontal_kernel);
    let top = (area.y as i32 - vertical_kernel.radius).max(0);
    let bottom = (area.y as i32 + area.height as i32 + vertical_kernel.radius).min(height as i32);
    let row_size = area.width as usize * 4;
    let rows = ((bottom - top) as usize).min(vertical_kernel.weights.len());
    let (mut horizontal, _temporary_lease) = allocate::<f32>(row_size * rows)?;
    let mut next_row = top;
    let (mut output, lease) = allocate::<u8>(count)?;
    // Reusable per-output-row offset table: hoists `(source_y % rows) * row_size` modulo divisions out of the per-pixel tap loop.
    let mut tap_rows: Vec<(f32, usize)> = Vec::with_capacity(vertical_kernel.weights.len());
    // Unlike local redaction, the background kernel must not fade at image edges.
    // Renormalize only the truncated taps; the interior loops are unchanged.
    let normalize = |weights: &[f32], start: usize, end: usize| {
        if spotlight && end - start != weights.len() {
            weights[start..end].iter().sum::<f32>().recip()
        } else {
            1.0
        }
    };
    let (mut edge_x, _edge_lease) = if spotlight {
        let (values, lease) = allocate::<f32>(area.width as usize)?;
        (values, Some(lease))
    } else {
        (Vec::new(), None)
    };
    for (x, factor) in edge_x.iter_mut().enumerate() {
        let base = area.x as i32 + x as i32 - horizontal_kernel.radius;
        let len = horizontal_kernel.weights.len() as i32;
        *factor = normalize(
            &horizontal_kernel.weights,
            (-base).clamp(0, len) as usize,
            (width as i32 - base).clamp(0, len) as usize,
        );
    }
    for y in 0..area.height as usize {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        // Compute each source row once; overwritten slots always precede this output row's kernel start.
        let required_end = (area.y as i32 + y as i32 + vertical_kernel.radius + 1).min(bottom);
        while next_row < required_end {
            if cancelled() {
                return Err(BlurError::Cancelled);
            }
            let slot = next_row as usize % rows;
            let row = &mut horizontal[slot * row_size..(slot + 1) * row_size];
            let src_row = &source[next_row as usize * width as usize * 4
                ..(next_row as usize + 1) * width as usize * 4];
            let weights = &horizontal_kernel.weights;
            let k_len = weights.len() as i32;
            let radius = horizontal_kernel.radius;
            // Performance audit optimization:
            // Split the horizontal pass into clipped border halos and an unclipped interior region (>97% of 4K width)
            // processed in 4-pixel (`[f32; 16]`) tiles. Each channel still accumulates taps in strictly ascending `0..k_len`
            // order so IEEE-754 rounding remains bit-identical while enabling 8-wide SIMD unrolling without inner branches.
            let interior_start = (radius - area.x as i32).max(0).min(area.width as i32) as usize;
            let interior_end = (width as i32 - k_len - area.x as i32 + radius + 1)
                .max(interior_start as i32)
                .min(area.width as i32) as usize;
            let convolve_edge = |range: std::ops::Range<usize>, dst_slice: &mut [f32]| {
                for (offset, dst) in dst_slice.chunks_exact_mut(4).enumerate() {
                    let x = range.start + offset;
                    let base_x = area.x as i32 + x as i32 - radius;
                    let k_start = (-base_x).max(0).min(k_len) as usize;
                    let k_end = (width as i32 - base_x).clamp(0, k_len) as usize;
                    let mut sum = [0.0f32; 4];
                    if k_start < k_end {
                        let px_start = (base_x + k_start as i32) as usize * 4;
                        let px_end = px_start + (k_end - k_start) * 4;
                        for (px, &weight) in src_row[px_start..px_end]
                            .chunks_exact(4)
                            .zip(&weights[k_start..k_end])
                        {
                            for channel in 0..4 {
                                sum[channel] += px[channel] as f32 * weight;
                            }
                        }
                    }
                    if let Some(&factor) = edge_x.get(x) {
                        sum.iter_mut().for_each(|c| *c *= factor);
                    }
                    dst.copy_from_slice(&sum);
                }
            };
            convolve_edge(0..interior_start, &mut row[..interior_start * 4]);
            let interior = &mut row[interior_start * 4..interior_end * 4];
            let mut x = interior_start;
            let mut tiles = interior.chunks_exact_mut(16);
            for dst16 in &mut tiles {
                let px_base = (area.x as i32 + x as i32 - radius) as usize * 4;
                let mut sum = [0.0f32; 16];
                for (tap, &weight) in weights.iter().enumerate() {
                    let win = &src_row[px_base + tap * 4..px_base + tap * 4 + 16];
                    for i in 0..16 {
                        sum[i] += win[i] as f32 * weight;
                    }
                }
                dst16.copy_from_slice(&sum);
                x += 4;
            }
            for dst4 in tiles.into_remainder().chunks_exact_mut(4) {
                let px_base = (area.x as i32 + x as i32 - radius) as usize * 4;
                let mut sum = [0.0f32; 4];
                for (tap, &weight) in weights.iter().enumerate() {
                    let px = &src_row[px_base + tap * 4..px_base + tap * 4 + 4];
                    for c in 0..4 {
                        sum[c] += px[c] as f32 * weight;
                    }
                }
                dst4.copy_from_slice(&sum);
                x += 1;
            }
            convolve_edge(
                interior_end..area.width as usize,
                &mut row[interior_end * 4..],
            );
            next_row += 1;
        }
        let base_y = area.y as i32 + y as i32 - vertical_kernel.radius;
        let vk_len = vertical_kernel.weights.len() as i32;
        let vk_start = (top - base_y).max(0).min(vk_len) as usize;
        let vk_end = (bottom - base_y).clamp(0, vk_len) as usize;
        let row_factor = normalize(&vertical_kernel.weights, vk_start, vk_end);
        // Performance audit optimization:
        // Pre-bind row slices once per output row `y` (eliminating ~800M 64-bit `% rows` divisions on 4K) and
        // accumulate 16 pixels (`[f32; 64]`) per strip so `sum` stays in registers/L1 cache while streaming
        // contiguous floats instead of striding across `row_size` (`61 KiB`) on every tap. Addition order per
        // channel is strictly identical (`vk_start..vk_end`), guaranteeing bit-identical outputs.
        tap_rows.clear();
        for (offset, &weight) in vertical_kernel.weights[vk_start..vk_end].iter().enumerate() {
            let source_y = (base_y + (vk_start + offset) as i32) as usize;
            let row_offset = (source_y % rows) * row_size;
            tap_rows.push((weight, row_offset));
        }
        let out_row = &mut output[y * row_size..(y + 1) * row_size];
        let mut col = 0usize;
        let mut strips = out_row.chunks_exact_mut(64);
        for dst64 in &mut strips {
            let mut sum = [0.0f32; 64];
            for &(weight, row_offset) in &tap_rows {
                let src = &horizontal[row_offset + col..row_offset + col + 64];
                for i in 0..64 {
                    sum[i] += src[i] * weight;
                }
            }
            for i in 0..64 {
                dst64[i] = (sum[i] * row_factor).round().clamp(0.0, 255.0) as u8;
            }
            col += 64;
        }
        let rem = strips.into_remainder();
        if !rem.is_empty() {
            let mut sum = [0.0f32; 64];
            let len = rem.len();
            for &(weight, row_offset) in &tap_rows {
                let src = &horizontal[row_offset + col..row_offset + col + len];
                for i in 0..len {
                    sum[i] += src[i] * weight;
                }
            }
            for i in 0..len {
                rem[i] = (sum[i] * row_factor).round().clamp(0.0, 255.0) as u8;
            }
        }
        if spotlight {
            let first = ((area.y as usize + y) * width as usize + area.x as usize) * 4;
            preserve_coverage(&source[first..first + row_size], out_row);
        }
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    Ok(Pixels::from_reserved(output, lease))
}

// Blur color, not the document's coverage. Transparent erasures and padding
// must not grow blurred color back into pixels that the user removed.
fn preserve_coverage(source: &[u8], row: &mut [u8]) {
    for (original, blurred) in source.chunks_exact(4).zip(row.chunks_exact_mut(4)) {
        let alpha = u32::from(original[3]);
        let weight = u32::from(blurred[3]);
        if weight == alpha {
            continue;
        }
        if alpha == 0 || weight == 0 {
            blurred.copy_from_slice(original);
        } else {
            for channel in &mut blurred[..3] {
                *channel = ((u32::from(*channel) * alpha + weight / 2) / weight).min(alpha) as u8;
            }
            blurred[3] = original[3];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_kernel_matches_independent_impulse_reference() {
        let mut bytes = vec![0; 17 * 17 * 4];
        bytes[(8 * 17 + 8) * 4..(8 * 17 + 8) * 4 + 4].fill(255);
        let source: Pixels = bytes.into();
        let area = Region {
            x: 0,
            y: 0,
            width: 17,
            height: 17,
        };
        let sigma = 1.4f64;
        let radius = (3.0 * sigma).ceil() as i32;
        let weight = |x: i32| (-(x as f64).powi(2) / (2.0 * sigma * sigma)).exp();
        let total: f64 = (-radius..=radius).map(weight).sum();
        let result = region_precise(&source, (17, 17), area, sigma as f32, || false).unwrap();
        for y in -radius..=radius {
            for x in -radius..=radius {
                let expected = (255.0 * weight(x) * weight(y) / (total * total)).round() as u8;
                let index = (((8 + y) * 17 + 8 + x) * 4) as usize;
                assert_eq!(result[index], expected);
            }
        }
        let rounded = region(&source, (17, 17), area, 1, || false).unwrap();
        assert_ne!(&result[..], &rounded[..]);
        for sigma in [f32::NAN, f32::INFINITY, 0.5, 65.0] {
            assert!(matches!(
                region_precise(&source, (17, 17), area, sigma, || false),
                Err(BlurError::InvalidInput)
            ));
        }
    }
    #[test]
    fn rolling_rows_match_independent_single_row_evaluation_after_wraparound() {
        let source: Pixels = (0..17 * 80)
            .flat_map(|i| {
                let alpha = (i % 256) as u8;
                [alpha / 3, alpha / 2, alpha, alpha]
            })
            .collect::<Vec<_>>()
            .into();
        let area = Region {
            x: 3,
            y: 7,
            width: 9,
            height: 60,
        };
        for sigma in [1, 3, 16, 64] {
            let full = region(&source, (17, 80), area, sigma, || false).unwrap();
            for row in [0, 1, 7, 13, 31, 59] {
                let independent = region(
                    &source,
                    (17, 80),
                    Region {
                        y: area.y + row,
                        height: 1,
                        ..area
                    },
                    sigma,
                    || false,
                )
                .unwrap();
                let start = row as usize * 9 * 4;
                assert_eq!(
                    &full[start..start + 36],
                    &independent[..],
                    "sigma={sigma} row={row}"
                );
            }
        }
    }
    #[test]
    fn impulse_spreads_symmetrically_and_preserves_premultiplied_channels() {
        let mut bytes = vec![0; 15 * 15 * 4];
        bytes[(7 * 15 + 7) * 4..(7 * 15 + 7) * 4 + 4].copy_from_slice(&[32, 64, 128, 128]);
        let source: Pixels = bytes.into();
        let result = region(
            &source,
            (15, 15),
            Region {
                x: 0,
                y: 0,
                width: 15,
                height: 15,
            },
            1,
            || false,
        )
        .unwrap();
        let alpha = |x: usize, y: usize| result[(y * 15 + x) * 4 + 3];
        assert!(alpha(7, 7) > alpha(6, 7) && alpha(6, 7) > 0);
        assert_eq!(alpha(6, 7), alpha(8, 7));
        assert_eq!(alpha(7, 6), alpha(7, 8));
        assert!(result
            .chunks_exact(4)
            .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
        assert_eq!(source[(7 * 15 + 7) * 4 + 3], 128);
    }
    #[test]
    fn region_uses_source_halo_and_matches_full_frame_crop() {
        let source: Pixels = (0..32 * 20)
            .flat_map(|i| [(i % 200) as u8, 40, 80, 255])
            .collect::<Vec<_>>()
            .into();
        let full = region(
            &source,
            (32, 20),
            Region {
                x: 0,
                y: 0,
                width: 32,
                height: 20,
            },
            3,
            || false,
        )
        .unwrap();
        let part = region(
            &source,
            (32, 20),
            Region {
                x: 7,
                y: 5,
                width: 13,
                height: 9,
            },
            3,
            || false,
        )
        .unwrap();
        for y in 0..9 {
            assert_eq!(
                &part[y * 13 * 4..(y + 1) * 13 * 4],
                &full[((y + 5) * 32 + 7) * 4..((y + 5) * 32 + 20) * 4]
            );
        }
        assert!(full[3] < 255); // Outside images is transparent, not infinitely replicated edge pixels.
    }
    #[test]
    fn cancellation_and_invalid_regions_do_not_modify_source() {
        let source: Pixels = vec![255; 16 * 16 * 4].into();
        let area = Region {
            x: 0,
            y: 0,
            width: 16,
            height: 16,
        };
        assert_eq!(
            region(&source, (16, 16), area, 0, || false),
            Err(BlurError::InvalidInput)
        );
        assert_eq!(
            region(
                &source,
                (16, 16),
                Region {
                    x: u32::MAX,
                    ..area
                },
                1,
                || false
            ),
            Err(BlurError::InvalidInput)
        );
        let calls = std::cell::Cell::new(0);
        assert_eq!(
            region(&source, (16, 16), area, 2, || {
                calls.set(calls.get() + 1);
                calls.get() > 4
            }),
            Err(BlurError::Cancelled)
        );
        assert!(source.iter().all(|b| *b == 255));
    }
}
