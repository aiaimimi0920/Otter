//! Bounded premultiplied BGRA layer planes. All positions are signed document pixels.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};

#[path = "layer_raster_paint.rs"]
mod paint;

pub type Size = (u32, u32);
pub type Position = (i32, i32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LayerError {
    Invalid,
    Locked,
    Boundary,
    Clipped,
    Budget,
    Cancelled,
    Empty,
    Stale,
}

pub type Outcome<T> = Result<T, LayerError>;
#[derive(Clone, Debug)]
pub struct Plane {
    pub size: Size,
    pub pixels: Pixels,
    pub offset: Position,
}

pub fn blank(size: Size) -> Outcome<Pixels> {
    initialized(
        size,
        None,
        &crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
    )
}

fn initialized(size: Size, base: Option<&Plane>, stop: &impl Fn() -> bool) -> Outcome<Pixels> {
    let n = checked_image_bytes(size.0, size.1).ok_or(LayerError::Invalid)?;
    let mut lease = pixels::reserve(n).ok_or(LayerError::Budget)?;
    let mut data = Vec::new();
    data.try_reserve_exact(n).map_err(|_| LayerError::Budget)?;
    if !lease.grow_to(data.capacity()) {
        return Err(LayerError::Budget);
    }
    if let Some(base) = base {
        if !base.valid() {
            return Err(LayerError::Invalid);
        }
        // A full-size source over transparent black is the source itself,
        // except for channels above alpha. Initialize each row exactly once.
        for row in base.pixels.chunks_exact(size.0 as usize * 4) {
            if stop() {
                return Err(LayerError::Cancelled);
            }
            if is_premultiplied(row) {
                data.extend_from_slice(row);
            } else {
                let at = data.len();
                data.resize(at + row.len(), 0);
                blend_row(row, &mut data[at..], 255);
            }
        }
    } else {
        data.resize(n, 0);
    }
    Ok(Pixels::from_reserved(data, lease))
}

impl Plane {
    pub fn valid(&self) -> bool {
        checked_image_bytes(self.size.0, self.size.1) == Some(self.pixels.len())
            && self.offset.0.unsigned_abs() <= 65536
            && self.offset.1.unsigned_abs() <= 65536
    }
    pub fn alpha_at(&self, point: Position) -> u8 {
        let Some(x) = point.0.checked_sub(self.offset.0) else {
            return 0;
        };
        let Some(y) = point.1.checked_sub(self.offset.1) else {
            return 0;
        };
        if x as u32 >= self.size.0 || y as u32 >= self.size.1 || !self.valid() {
            return 0;
        }
        self.pixels[((y as u32 * self.size.0 + x as u32) * 4 + 3) as usize]
    }
    /// Erase hidden RGB even for malformed zero-alpha inputs. Blending operates on premultiplied samples.
    fn over(
        &self,
        out: &mut [u8],
        size: Size,
        opacity: u8,
        stop: &impl Fn() -> bool,
    ) -> Outcome<()> {
        if !self.valid() {
            return Err(LayerError::Invalid);
        }
        let (ox, oy) = self.offset;
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        let x = 0.max(ox);
        let end = (size.0 as i32).min(ox + w);
        if x >= end || opacity == 0 {
            return Ok(());
        }
        let width = (end - x) as usize * 4;
        for y in 0.max(oy)..(oy + h).min(size.1 as i32) {
            if stop() {
                return Err(LayerError::Cancelled);
            }
            let src = ((y - oy) * w + (x - ox)) as usize * 4;
            let dst = (y * size.0 as i32 + x) as usize * 4;
            let row = &self.pixels[src..src + width];
            let target = &mut out[dst..dst + width];
            if opacity == 255 && row.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
                target.copy_from_slice(row);
            } else {
                blend_row(row, target, opacity);
            }
        }
        Ok(())
    }
    /// Transparent margins may be removed from a plane but never from its document coordinates.
    pub fn trimmed(&self) -> Outcome<Self> {
        if !self.valid() {
            return Err(LayerError::Invalid);
        }
        let (w, h) = self.size;
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        for (y, row) in self.pixels.chunks_exact(w as usize * 4).enumerate() {
            if let Some(first) = row.chunks_exact(4).position(|p| p[3] != 0) {
                left = left.min(first as u32);
                top = top.min(y as u32);
                right = right
                    .max(w - row.chunks_exact(4).rev().position(|p| p[3] != 0).unwrap() as u32);
                bottom = y as u32 + 1;
            }
        }
        if right == 0 {
            return Err(LayerError::Empty);
        }
        if (right - left, bottom - top) == self.size {
            return Ok(self.clone());
        }
        self.region((left, top), (right - left, bottom - top))
    }
    pub fn region(&self, origin: Size, size: Size) -> Outcome<Self> {
        let (x, y) = origin;
        if !self.valid()
            || x.checked_add(size.0).is_none_or(|v| v > self.size.0)
            || y.checked_add(size.1).is_none_or(|v| v > self.size.1)
        {
            return Err(LayerError::Invalid);
        }
        let offset = (
            self.offset
                .0
                .checked_add(i32::try_from(x).map_err(|_| LayerError::Invalid)?)
                .ok_or(LayerError::Invalid)?,
            self.offset
                .1
                .checked_add(i32::try_from(y).map_err(|_| LayerError::Invalid)?)
                .ok_or(LayerError::Invalid)?,
        );
        if offset.0.unsigned_abs() > 65536 || offset.1.unsigned_abs() > 65536 {
            return Err(LayerError::Invalid);
        }
        let mut pixels = blank(size)?;
        let stride = size.0 as usize * 4;
        for (i, dst) in pixels
            .as_mut_unique()
            .unwrap()
            .chunks_exact_mut(stride)
            .enumerate()
        {
            let at = ((y + i as u32) * self.size.0 + x) as usize * 4;
            dst.copy_from_slice(&self.pixels[at..at + stride]);
        }
        Ok(Self {
            size,
            pixels,
            offset,
        })
    }
}
#[inline]
pub fn mul(a: u8, b: u8) -> u8 {
    ((a as u16 * b as u16 + 127) / 255) as u8
}

/// Validate persisted pixels before hashing or installing them. Unlike
/// compositing, a malformed transparent pixel must fail, not be repaired.
pub fn is_premultiplied(bytes: &[u8]) -> bool {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let bytes = if bytes.len() >= 32 && is_x86_feature_detected!("avx2") {
        let (blocks, tail) = bytes.as_chunks::<32>();
        // SAFETY: runtime detection gates all wide operations.
        if !unsafe { wide::valid(blocks) } {
            return false;
        }
        tail
    } else {
        bytes
    };
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let bytes = {
        let (blocks, tail) = bytes.as_chunks::<16>();
        if !x64::valid(blocks) {
            return false;
        }
        tail
    };
    let (pixels, tail) = bytes.as_chunks::<4>();
    tail.is_empty() && pixels.iter().all(|&[b, g, r, a]| b.max(g).max(r) <= a)
}

fn blend_row(row: &[u8], target: &mut [u8], opacity: u8) {
    source_over::<true>(row, target, opacity);
}

// Effect snapshots preserve the supplied BGRA channels even above alpha.
// Only layer planes sanitize them. Share the exact SIMD multiply and tails
// without cloning the pixel loop for every effect cancellation callback.
#[inline(never)]
pub(crate) fn blend_effect_row(row: &[u8], target: &mut [u8]) {
    source_over::<false>(row, target, 255);
}

fn source_over<const SANITIZE: bool>(row: &[u8], target: &mut [u8], opacity: u8) {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let (row, target) = if row.len() >= 32 && is_x86_feature_detected!("avx2") {
        let (src, row) = row.as_chunks::<32>();
        let (dst, target) = target.as_chunks_mut::<32>();
        // SAFETY: same runtime guard as validation; tails use the baseline kernels.
        unsafe { wide::blend::<SANITIZE>(src, dst, opacity) };
        (row, target)
    } else {
        (row, target)
    };
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let (row, target) = {
        let (src, row) = row.as_chunks::<16>();
        let (dst, target) = target.as_chunks_mut::<16>();
        x64::blend::<SANITIZE>(src, dst, opacity);
        (row, target)
    };
    for (s, d) in row.chunks_exact(4).zip(target.chunks_exact_mut(4)) {
        let empty = if SANITIZE { s[3] == 0 } else { s == [0; 4] };
        if empty {
            continue;
        }
        let a = mul(s[3], opacity);
        for i in 0..4 {
            let front = if SANITIZE { s[i].min(s[3]) } else { s[i] };
            d[i] = mul(front, opacity).saturating_add(mul(d[i], 255 - a));
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
mod x64 {
    use std::arch::x86_64::*;

    // SSE2 is a compile-time requirement for this module. Replicate each
    // pixel's alpha into all four byte lanes without requiring SSSE3.
    #[inline]
    fn alpha(p: __m128i) -> __m128i {
        unsafe {
            let a = _mm_srli_epi32::<24>(p);
            let pair = _mm_or_si128(a, _mm_slli_epi32::<16>(a));
            _mm_or_si128(pair, _mm_slli_epi16::<8>(pair))
        }
    }

    pub(super) fn valid(blocks: &[[u8; 16]]) -> bool {
        // SAFETY: every unaligned load covers exactly one complete block.
        blocks.iter().all(|block| unsafe {
            let p = _mm_loadu_si128(block.as_ptr().cast());
            _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_min_epu8(p, alpha(p)), p)) == 0xffff
        })
    }

    #[inline]
    fn scale(p: __m128i, factors: __m128i) -> __m128i {
        // floor((x + 128) * 257 / 65536) == round(x / 255) for 0..=255².
        unsafe {
            let rounded = |v, f| {
                let biased = _mm_add_epi16(_mm_mullo_epi16(v, f), _mm_set1_epi16(128));
                _mm_mulhi_epu16(biased, _mm_set1_epi16(257))
            };
            let lo = |v| _mm_unpacklo_epi8(v, _mm_setzero_si128());
            let hi = |v| _mm_unpackhi_epi8(v, _mm_setzero_si128());
            _mm_packus_epi16(rounded(lo(p), lo(factors)), rounded(hi(p), hi(factors)))
        }
    }

    pub(super) fn blend<const SANITIZE: bool>(src: &[[u8; 16]], dst: &mut [[u8; 16]], opacity: u8) {
        // SAFETY: each load/store stays inside its 16-byte array. Cropping
        // may misalign both slices, and the mutable destination is exclusive.
        unsafe {
            for (s, d) in src.iter().zip(dst) {
                let p = _mm_loadu_si128(s.as_ptr().cast());
                let a = alpha(p);
                let visible = if SANITIZE { a } else { p };
                if _mm_movemask_epi8(_mm_cmpeq_epi8(visible, _mm_setzero_si128())) == 0xffff {
                    continue;
                }
                let clean = if SANITIZE { _mm_min_epu8(p, a) } else { p };
                let (front, coverage) = if opacity == 255 {
                    (clean, a)
                } else {
                    let scaled = scale(clean, _mm_set1_epi8(opacity as i8));
                    (scaled, alpha(scaled))
                };
                let back = _mm_loadu_si128(d.as_ptr().cast());
                let rest = scale(back, _mm_xor_si128(coverage, _mm_set1_epi8(-1)));
                _mm_storeu_si128(d.as_mut_ptr().cast(), _mm_adds_epu8(front, rest));
            }
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
mod wide {
    use std::arch::x86_64::*;

    // The byte shuffle is local to each 128-bit lane, four pixels per lane.
    #[target_feature(enable = "avx2")]
    fn alpha(p: __m256i) -> __m256i {
        let four = _mm_setr_epi32(0x03030303, 0x07070707, 0x0b0b0b0b, 0x0f0f0f0f);
        _mm256_shuffle_epi8(p, _mm256_broadcastsi128_si256(four))
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn valid(blocks: &[[u8; 32]]) -> bool {
        for block in blocks {
            // SAFETY: unaligned load of a single complete eight-pixel block.
            let p = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
            let excess = _mm256_subs_epu8(p, alpha(p));
            if _mm256_testz_si256(excess, excess) == 0 {
                return false;
            }
        }
        true
    }

    #[target_feature(enable = "avx2")]
    fn scale(p: __m256i, factors: __m256i) -> __m256i {
        // Same exact rounded division as SSE2. Packing reverses the two
        // lane-local unpacks, leaving the pixel order unchanged.
        let rounded = |v, f| {
            let biased = _mm256_add_epi16(_mm256_mullo_epi16(v, f), _mm256_set1_epi16(128));
            _mm256_mulhi_epu16(biased, _mm256_set1_epi16(257))
        };
        let lo = |v| _mm256_unpacklo_epi8(v, _mm256_setzero_si256());
        let hi = |v| _mm256_unpackhi_epi8(v, _mm256_setzero_si256());
        _mm256_packus_epi16(rounded(lo(p), lo(factors)), rounded(hi(p), hi(factors)))
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn blend<const SANITIZE: bool>(src: &[[u8; 32]], dst: &mut [[u8; 32]], opacity: u8) {
        for (s, d) in src.iter().zip(dst) {
            // SAFETY: arrays bound every load/store, including unaligned crops;
            // the destination is exclusive and is never read across a row end.
            unsafe {
                let p = _mm256_loadu_si256(s.as_ptr().cast());
                let a = alpha(p);
                let visible = if SANITIZE { a } else { p };
                if _mm256_testz_si256(visible, visible) != 0 {
                    continue;
                }
                let clean = if SANITIZE { _mm256_min_epu8(p, a) } else { p };
                let (front, coverage) = if opacity == 255 {
                    (clean, a)
                } else {
                    let scaled = scale(clean, _mm256_set1_epi8(opacity as i8));
                    (scaled, alpha(scaled))
                };
                let back = _mm256_loadu_si256(d.as_ptr().cast());
                let rest = scale(back, _mm256_xor_si256(coverage, _mm256_set1_epi8(-1)));
                _mm256_storeu_si256(d.as_mut_ptr().cast(), _mm256_adds_epu8(front, rest));
            }
        }
    }
}

pub fn compose(
    size: Size,
    layers: impl IntoIterator<Item = (Plane, u8)>,
    stop: impl Fn() -> bool,
) -> Outcome<Pixels> {
    if stop() {
        return Err(LayerError::Cancelled);
    }
    let mut layers = layers.into_iter().peekable();
    let mut out = match layers.peek() {
        Some((base, 255)) if base.size == size && base.offset == (0, 0) => {
            let pixels = initialized(size, Some(base), &stop)?;
            layers.next();
            pixels
        }
        _ => blank(size)?,
    };
    for (plane, opacity) in layers {
        plane.over(out.as_mut_unique().unwrap(), size, opacity, &stop)?;
    }
    Ok(out)
}

#[cfg(test)]
#[path = "layer_raster_tests.rs"]
mod tests;
