//! Four-connected container segmentation. Queue horizontal spans rather than
//! individual pixels, then reuse the spans to classify ink without an RGB map.
use super::{InpaintError, PixelRect, MAX_CC_QUEUE};
use crate::translation_color_fit::{self as color, Rgb};

const BG_DIFF_THRESHOLD: u16 = 78;
const MAX_RUN: usize = 4096;

// Full channel histograms avoid aliasing repeated UI patterns at a fixed stride.
pub(super) struct Median {
    bins: [[u32; 256]; 3],
    count: u32,
}

impl Median {
    pub(super) fn new() -> Self {
        Self {
            bins: [[0; 256]; 3],
            count: 0,
        }
    }

    #[inline]
    pub(super) fn add(&mut self, [r, g, b]: Rgb) {
        self.bins[0][r as usize] += 1;
        self.bins[1][g as usize] += 1;
        self.bins[2][b as usize] += 1;
        self.count += 1;
    }

    pub(super) fn rgb(&self) -> Option<Rgb> {
        (self.count != 0).then(|| {
            std::array::from_fn(|c| {
                let mut sum = 0;
                for (i, n) in self.bins[c].iter().enumerate() {
                    sum += n;
                    if sum > self.count / 2 {
                        return i as u8;
                    }
                }
                unreachable!("each channel has count samples")
            })
        })
    }
}

struct Spans {
    seen: Vec<bool>,
    runs: Vec<(u32, u32)>,
    head: usize,
    width: usize,
}

impl Spans {
    // Claim a run on discovery, including overhangs on either side of the
    // parent. Fixed chunk boundaries cap work between cancellation checks.
    fn claim(&mut self, seed: usize) -> Result<usize, InpaintError> {
        if self.runs.len() - self.head >= MAX_CC_QUEUE {
            return Err(InpaintError::Budget);
        }
        let x = seed % self.width;
        let lo = seed - x % MAX_RUN;
        let hi = (seed - x + self.width).min(lo + MAX_RUN);
        let mut left = seed;
        let mut right = seed + 1;
        while left > lo && !self.seen[left - 1] {
            left -= 1;
        }
        while right < hi && !self.seen[right] {
            right += 1;
        }
        // Bound capacity to one 8-byte span per pixel even for a one-column ROI.
        // With seen and foreground this stays within the 12-byte scratch lease.
        if self.runs.len() == self.runs.capacity() {
            let n = self.runs.len();
            self.runs
                .try_reserve_exact(n.max(64).min(self.seen.len() - n))
                .map_err(|_| InpaintError::Budget)?;
        }
        self.seen[left..right].fill(true);
        self.runs.push((left as u32, right as u32));
        Ok(right)
    }

    fn scan(&mut self, mut i: usize, end: usize) -> Result<(), InpaintError> {
        while i < end {
            if self.seen[i] {
                i += 1;
            } else {
                i = self.claim(i)?;
            }
        }
        Ok(())
    }
}

pub(super) fn foreground(
    source: &[u8],
    stride: usize,
    region: PixelRect,
    dividers: &[bool],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<bool>, InpaintError> {
    let w = region.width;
    let area = dividers.len();
    u32::try_from(area).map_err(|_| InpaintError::Budget)?;
    let mut fg = vec![false; area];
    let mut spans = Spans {
        seen: dividers.to_vec(),
        runs: Vec::new(),
        head: 0,
        width: w,
    };
    let pixels = |l: usize, r: usize| {
        let start = ((region.y + l / w) * stride + region.x + l % w) * 4;
        source[start..start + (r - l) * 4].chunks_exact(4)
    };
    for seed in 0..area {
        if seed % 8192 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        if spans.seen[seed] {
            continue;
        }
        spans.runs.clear();
        spans.head = 0;
        spans.claim(seed)?;
        let mut median = Median::new();
        while let Some(&(l, r)) = spans.runs.get(spans.head) {
            spans.head += 1;
            let (l, r) = (l as usize, r as usize);
            // Chunks are not dividers: continue across seams, never row ends.
            if w > MAX_RUN {
                if l % w != 0 && !spans.seen[l - 1] {
                    spans.claim(l - 1)?;
                }
                if r % w != 0 && !spans.seen[r] {
                    spans.claim(r)?;
                }
            }
            if l >= w {
                spans.scan(l - w, r - w)?;
            }
            if l < area - w {
                spans.scan(l + w, r + w)?;
            }
            for p in pixels(l, r) {
                median.add(color::straight(p));
            }
            if median.count as usize % 8192 < r - l && cancelled() {
                return Err(InpaintError::Cancelled);
            }
        }
        let bg = median.rgb().expect("a seed contains at least one pixel");
        let mut painted = 0;
        for &(l, r) in &spans.runs {
            let (l, r) = (l as usize, r as usize);
            for (hit, p) in fg[l..r].iter_mut().zip(pixels(l, r)) {
                *hit = color::ink_distance(color::straight(p), bg) >= BG_DIFF_THRESHOLD;
            }
            painted += r - l;
            if painted >= 8192 {
                if cancelled() {
                    return Err(InpaintError::Cancelled);
                }
                painted = 0;
            }
        }
    }
    Ok(fg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_small_divider_patterns_match_pixel_flood_and_sorted_channels() {
        let region = PixelRect {
            x: 0,
            y: 0,
            width: 3,
            height: 3,
        };
        let image: Vec<u8> = (0..9u8)
            .flat_map(|i| {
                [
                    i * 9,
                    (8 - i) * 11,
                    i * 13,
                    if i % 3 == 0 { 128 } else { 255 },
                ]
            })
            .collect();
        let pixel = |i: usize| color::read(&image, 3, i % 3, i / 3);
        for bits in 0..512 {
            let mask: [bool; 9] = std::array::from_fn(|i| bits & (1 << i) != 0);
            let mut seen = mask;
            let mut expected = [false; 9];
            for seed in 0..9 {
                if seen[seed] {
                    continue;
                }
                let mut stack = vec![seed];
                let mut connected = Vec::new();
                while let Some(p) = stack.pop() {
                    if seen[p] {
                        continue;
                    }
                    seen[p] = true;
                    connected.push(p);
                    for q in 0usize..9 {
                        if (q % 3).abs_diff(p % 3) + (q / 3).abs_diff(p / 3) == 1 {
                            stack.push(q);
                        }
                    }
                }
                let median = std::array::from_fn(|c| {
                    let mut values: Vec<_> = connected.iter().map(|&i| pixel(i)[c]).collect();
                    values.sort_unstable();
                    values[values.len() / 2]
                });
                for i in connected {
                    expected[i] = color::ink_distance(pixel(i), median) >= BG_DIFF_THRESHOLD;
                }
            }
            assert_eq!(
                foreground(&image, 3, region, &mask, &|| false).unwrap(),
                expected,
                "mask {bits:09b}"
            );
        }
    }

    #[test]
    fn wide_spans_cross_chunks_in_both_directions_and_allow_cancellation() {
        let width = 3 * MAX_RUN + 5;
        let region = PixelRect {
            x: 0,
            y: 0,
            width,
            height: 2,
        };
        let mut mask = vec![false; 2 * width];
        mask[..width].fill(true);
        mask[MAX_RUN + 1] = false;
        let mut image = [245, 245, 245, 255].repeat(2 * width);
        image[width * 4..(width + MAX_RUN) * 4].fill(0);
        image[(2 * width - 5) * 4..].fill(0);
        let fg = foreground(&image, width, region, &mask, &|| false).unwrap();
        assert!(fg[..width].iter().all(|&hit| !hit));
        for (x, &hit) in fg[width..].iter().enumerate() {
            assert_eq!(hit, x < MAX_RUN || x >= width - 5, "column {x}");
        }
        let checks = std::cell::Cell::new(0);
        let result = foreground(&image, width, region, &mask, &|| {
            checks.set(checks.get() + 1);
            checks.get() == 2
        });
        assert!(matches!(result, Err(InpaintError::Cancelled)));
    }
}
