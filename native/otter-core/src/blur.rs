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

pub static NEVER_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Share one concrete callback type across raster jobs without dynamic dispatch in row loops.
/// Non-cancelling callers pass `cancel_check(&NEVER_CANCEL)` so every call site shares this exact RPIT opaque type.
#[inline]
pub fn cancel_check(flag: &std::sync::atomic::AtomicBool) -> impl Fn() -> bool + Copy + '_ {
    move || flag.load(std::sync::atomic::Ordering::Acquire)
}

#[inline]
pub fn never_cancel() -> impl Fn() -> bool + Copy {
    cancel_check(&NEVER_CANCEL)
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
    region_precise_ref(source, size, area, sigma, &cancelled)
}

pub fn region_precise_atomic(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: f32,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    if !sigma.is_finite() || !(1.0..=64.0).contains(&sigma) {
        return Err(BlurError::InvalidInput);
    }
    region_axes_atomic(source, size, area, (sigma, sigma), false, cancel)
}

#[inline(never)]
pub(crate) fn region_axes_atomic(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: (f32, f32),
    spotlight: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    region_axes(source, size, area, sigma, spotlight, &cancel_check(cancel))
}

pub(crate) fn region_precise_ref<F: Fn() -> bool>(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: f32,
    cancelled: &F,
) -> Result<Pixels, BlurError> {
    if !sigma.is_finite() || !(1.0..=64.0).contains(&sigma) {
        return Err(BlurError::InvalidInput);
    }
    region_axes(source, size, area, (sigma, sigma), false, cancelled)
}

fn region_axes<F: Fn() -> bool>(
    source: &Pixels,
    size: (u32, u32),
    area: Region,
    sigma: (f32, f32),
    spotlight: bool,
    cancelled: &F,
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
                    // Keep independent channels together even in size-optimized builds. Never
                    // reassociate taps: their order determines the final rounded byte.
                    for (pixel, src) in sum
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(win.as_chunks::<4>().0)
                    {
                        pixel[0] += src[0] as f32 * weight;
                        pixel[1] += src[1] as f32 * weight;
                        pixel[2] += src[2] as f32 * weight;
                        pixel[3] += src[3] as f32 * weight;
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
                for (pixel, src) in sum
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                {
                    pixel[0] += src[0] * weight;
                    pixel[1] += src[1] * weight;
                    pixel[2] += src[2] * weight;
                    pixel[3] += src[3] * weight;
                }
            }
            for i in 0..64 {
                // Float-to-u8 casts already saturate at both endpoints.
                dst64[i] = (sum[i] * row_factor).round() as u8;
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
                rem[i] = (sum[i] * row_factor).round() as u8;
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
#[path = "blur_tests.rs"]
mod tests;
