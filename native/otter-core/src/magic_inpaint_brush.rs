//! On flat UI paper a side sample can be a glyph, not a horizontal gradient.
//! Infer paper from unmasked pixels, and continue only independently supported rules.
use super::{pixels, InpaintError, InpaintPatch, PixelRect, Pixels};

type Pixel = [u8; 4];

pub(super) struct Paper {
    color: Pixel,
    horizontal: Vec<Option<Pixel>>,
    vertical: Vec<Option<Pixel>>,
}

impl Paper {
    pub(super) fn detect(
        src: &[u8],
        (w, h): (usize, usize),
        r: PixelRect,
        mask: &[u8],
    ) -> Option<Self> {
        if !(10..=128).contains(&r.height) || !(10..=768).contains(&r.width) {
            return None;
        }
        let pixels = src.as_chunks::<4>().0;
        let at = |x: usize, y: usize| pixels[y * w + x];
        let samples = || {
            (r.y..r.bottom())
                .flat_map(|y| &pixels[y * w + r.x..y * w + r.right()])
                .zip(mask)
        };
        let mut color = [0; 4];
        let mut votes = 0;
        let mut exterior = 0;
        for (&p, &m) in samples() {
            if p[3] != 255 {
                return None;
            }
            if m != 0 {
                continue;
            }
            exterior += 1;
            if votes == 0 {
                color = p;
            }
            votes += if p == color { 1 } else { -1 };
        }
        if exterior < 32 || votes == 0 {
            return None;
        }
        let mut near = 0;
        let mut sides = [0; 4];
        for (i, (&p, &m)) in samples().enumerate() {
            if p != color || m != 0 {
                continue;
            }
            near += 1;
            let (x, y) = (i % r.width, i / r.width);
            for (count, edge) in
                sides
                    .iter_mut()
                    .zip([y < 2, y + 2 >= r.height, x < 2, x + 2 >= r.width])
            {
                *count += usize::from(edge);
            }
        }
        // Exact equality, not a near-black threshold: retain gradients and photos.
        if near * 5 < exterior * 3
            || sides
                .iter()
                .zip([r.width, r.width, r.height, r.height])
                .any(|(&n, len)| n * 3 < len * 2)
        {
            return None;
        }
        let rules = |start: usize,
                     end: usize,
                     limit: usize,
                     lines: usize,
                     read: &dyn Fn(usize, usize) -> Pixel| {
            (0..lines)
                .map(|i| {
                    // A pair of two-pixel serifs is not enough to infer a divider.
                    let depth = (r.height / 3)
                        .clamp(8, 16)
                        .min(start + 1)
                        .min(limit - end + 1);
                    if depth < 3 {
                        return None;
                    }
                    let p = read(i, start);
                    (p != color
                        && (1..3).all(|d| read(i, start + d) == p && read(i, end - d) == p)
                        && (0..depth).all(|d| read(i, start - d) == p && read(i, end + d) == p))
                    .then_some(p)
                })
                .collect::<Vec<_>>()
        };
        let horizontal = rules(r.x, r.right() - 1, w - 1, r.height, &|y, x| at(x, r.y + y));
        let vertical = rules(r.y, r.bottom() - 1, h - 1, r.width, &|x, y| at(r.x + x, y));
        // Broad bands need the original profile matching path.
        if [&horizontal, &vertical]
            .iter()
            .any(|lines| lines.iter().filter(|v| v.is_some()).count() * 4 > lines.len())
        {
            return None;
        }
        Some(Self {
            color,
            horizontal,
            vertical,
        })
    }

    pub(super) fn paint(
        &self,
        out: &mut [u8],
        r: PixelRect,
        mask: &[u8],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), InpaintError> {
        for (y, row) in out.chunks_exact_mut(r.width * 4).enumerate() {
            if y % 16 == 0 && cancelled() {
                return Err(InpaintError::Cancelled);
            }
            for (x, dst) in row.chunks_exact_mut(4).enumerate() {
                if mask[y * r.width + x] != 0 {
                    dst.copy_from_slice(
                        &self.horizontal[y]
                            .or(self.vertical[x])
                            .unwrap_or(self.color),
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn fill(
        &self,
        r: PixelRect,
        mask: &[u8],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<InpaintPatch, InpaintError> {
        let lease = pixels::reserve(mask.len() * 4).ok_or(InpaintError::Budget)?;
        let mut out = vec![0; mask.len() * 4];
        self.paint(&mut out, r, mask, cancelled)?;
        Ok(InpaintPatch {
            rect: r,
            pixels: Pixels::from_reserved(out, lease),
            used_fmm: false,
        })
    }
}
