//! Ink-budgeted horizontal gutter banding and minimum-dimension background padding for silent OCR.
//! Keeps each Loom OCR invocation within the 1 GiB runtime job-memory cap and 256 KiB attachment budget.
use crate::pixels::{self, Pixels};

#[cfg(test)]
#[path = "silent_ocr_tiling_tests.rs"]
mod tests;

pub const MIN_TILE_DIM: u32 = 96;
pub const MAX_RAW_BAND_PIXELS: u64 = 480_000;
pub const MAX_ACTIVE_BAND_PIXELS: u64 = 115_000;
pub const MAX_BANDS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub top: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct Plan {
    width: u32,
    height: u32,
    bg: [u8; 3],
    seam_costs: Vec<u32>,
    bands: Vec<Band>,
    passthrough: bool,
}

impl Plan {
    pub fn build(width: u32, height: u32, pixels: &[u8]) -> Option<Self> {
        if width == 0
            || height == 0
            || crate::viewport::checked_image_bytes(width, height) != Some(pixels.len())
        {
            return None;
        }
        let (bg, transparent) = sample_border_bg(width, height, pixels);
        let (spans, seam_costs) = scan_rows(width, height, pixels, bg);
        let raw_total = u64::from(width) * u64::from(height);
        let active_total: u64 = spans.iter().copied().sum();
        let single = raw_total <= MAX_RAW_BAND_PIXELS && active_total <= MAX_ACTIVE_BAND_PIXELS;
        let passthrough = single && !transparent && width >= MIN_TILE_DIM && height >= MIN_TILE_DIM;
        let bands = if single {
            vec![Band { top: 0, height }]
        } else {
            partition_bands(width, height, &spans, &seam_costs, active_total)
        };
        Some(Self {
            width,
            height,
            bg,
            seam_costs,
            bands,
            passthrough,
        })
    }

    pub fn bands(&self) -> &[Band] {
        &self.bands
    }

    pub fn is_passthrough(&self) -> bool {
        self.passthrough && self.bands.len() == 1
    }

    pub fn bisect(&self, band: Band) -> Option<[Band; 2]> {
        if band.height < 48 || band.top.checked_add(band.height)? > self.height {
            return None;
        }
        let mid = band.top + band.height / 2;
        let cut = (band.top + band.height / 3..=band.top + (band.height * 2) / 3)
            .min_by_key(|&y| (self.seam_costs[y as usize], y.abs_diff(mid)))
            .filter(|&y| y > band.top && y < band.top + band.height)?;
        Some([
            Band {
                top: band.top,
                height: cut - band.top,
            },
            Band {
                top: cut,
                height: band.top + band.height - cut,
            },
        ])
    }

    pub fn materialize(&self, pixels: &[u8], band: Band) -> Option<(u32, u32, Pixels)> {
        if crate::viewport::checked_image_bytes(self.width, self.height) != Some(pixels.len())
            || band.height == 0
            || band.top.checked_add(band.height)? > self.height
        {
            return None;
        }
        let bg = band_bg(self.width, band, pixels).unwrap_or(self.bg);
        let (out_w, out_h) = (self.width.max(MIN_TILE_DIM), band.height.max(MIN_TILE_DIM));
        let len = crate::viewport::checked_image_bytes(out_w, out_h)?;
        let lease = pixels::reserve(len)?;
        let mut out = Vec::with_capacity(len);
        out.resize(len, 255);
        for px in out.chunks_exact_mut(4) {
            px[..3].copy_from_slice(&bg);
        }
        let (pad_x, pad_y) = ((out_w - self.width) / 2, (out_h - band.height) / 2);
        let (ss, ds) = (self.width as usize * 4, out_w as usize * 4);
        for ry in 0..band.height as usize {
            let so = (band.top as usize + ry) * ss;
            let doff = (pad_y as usize + ry) * ds + pad_x as usize * 4;
            for (s, d) in pixels[so..so + ss]
                .chunks_exact(4)
                .zip(out[doff..doff + ss].chunks_exact_mut(4))
            {
                let rgb = composite_rgb(s, bg);
                d[..3].copy_from_slice(&rgb);
            }
        }
        Some((out_w, out_h, Pixels::from_reserved(out, lease)))
    }
}

fn composite_rgb(px: &[u8], bg: [u8; 3]) -> [u8; 3] {
    match px[3] {
        255 => [px[0], px[1], px[2]],
        0 => bg,
        a => {
            let inv = u16::from(255 - a);
            std::array::from_fn(|i| {
                px[i].saturating_add(((u16::from(bg[i]) * inv + 127) / 255) as u8)
            })
        }
    }
}

fn avg_rgb<'a>(pixels: impl Iterator<Item = &'a [u8]>) -> Option<[u8; 3]> {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for px in pixels.filter(|px| px[3] == 255) {
        sum = std::array::from_fn(|c| sum[c] + u64::from(px[c]));
        n += 1;
    }
    (n > 0).then(|| std::array::from_fn(|c| (sum[c] / n) as u8))
}

fn sample_border_bg(w: u32, h: u32, pixels: &[u8]) -> ([u8; 3], bool) {
    let transparent = pixels.chunks_exact(4).any(|px| px[3] < 255);
    let border = pixels.chunks_exact(4).enumerate().filter_map(|(i, px)| {
        let (x, y) = ((i as u32) % w, (i as u32) / w);
        (y == 0 || y + 1 == h || x == 0 || x + 1 == w).then_some(px)
    });
    (avg_rgb(border).unwrap_or([255; 3]), transparent)
}

fn band_bg(w: u32, band: Band, pixels: &[u8]) -> Option<[u8; 3]> {
    let s = w as usize * 4;
    let top = pixels[band.top as usize * s..(band.top as usize + 1) * s].chunks_exact(4);
    let btm_y = (band.top + band.height - 1) as usize;
    let btm = pixels[btm_y * s..(btm_y + 1) * s].chunks_exact(4);
    avg_rgb(top.step_by(4).chain(btm.step_by(4)))
}

fn scan_rows(width: u32, height: u32, pixels: &[u8], bg: [u8; 3]) -> (Vec<u64>, Vec<u32>) {
    let stride = width as usize * 4;
    let (mut spans, mut costs) = (
        Vec::with_capacity(height as usize),
        Vec::with_capacity(height as usize),
    );
    for y in 0..height as usize {
        let row = &pixels[y * stride..(y + 1) * stride];
        let prev_row = (y > 0).then(|| &pixels[(y - 1) * stride..y * stride]);
        let (mut fx, mut lx, mut he, mut ve) = (u32::MAX, 0u32, 0u32, 0u32);
        let mut prev = composite_rgb(&row[..4], bg);
        for x in 0..width as usize {
            let cur = composite_rgb(&row[x * 4..x * 4 + 4], bg);
            if x > 0 && diff3(cur, prev) >= 8 {
                he += 1;
                (fx, lx) = (fx.min(x as u32 - 1), x as u32);
            }
            if prev_row.is_some_and(|pr| diff3(cur, composite_rgb(&pr[x * 4..x * 4 + 4], bg)) >= 8)
            {
                ve += 1;
            }
            prev = cur;
        }
        spans.push(if fx <= lx { u64::from(lx - fx + 1) } else { 0 });
        costs.push(he.saturating_mul(2).saturating_add(ve));
    }
    (spans, costs)
}

fn diff3(a: [u8; 3], b: [u8; 3]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

fn partition_bands(
    width: u32,
    height: u32,
    spans: &[u64],
    costs: &[u32],
    active_total: u64,
) -> Vec<Band> {
    let step = 24u32.min(height);
    let cap = active_total
        .div_ceil(MAX_BANDS as u64)
        .max(MAX_ACTIVE_BAND_PIXELS);
    let (mut bands, mut top) = (Vec::new(), 0u32);
    while top < height {
        if bands.len() + 1 >= MAX_BANDS {
            bands.push(Band {
                top,
                height: height - top,
            });
            break;
        }
        let (mut end, mut acc) = (top, 0u64);
        while end < height {
            let (nh, na) = (end - top + 1, acc + spans[end as usize]);
            if nh > step && (u64::from(width) * u64::from(nh) > MAX_RAW_BAND_PIXELS || na > cap) {
                break;
            }
            (acc, end) = (na, end + 1);
        }
        if end >= height {
            bands.push(Band {
                top,
                height: height - top,
            });
            break;
        }
        let low = (top + ((end - top) * 3) / 5).max(top + step.min(end - top));
        let cut = (low..=end)
            .min_by_key(|&y| (costs[y as usize], end - y))
            .unwrap_or(end)
            .max(top + 1);
        bands.push(Band {
            top,
            height: cut - top,
        });
        top = cut;
    }
    let active: Vec<Band> = bands
        .iter()
        .copied()
        .filter(|b| {
            costs[b.top as usize..(b.top + b.height) as usize]
                .iter()
                .any(|&c| c > 0)
        })
        .collect();
    if active.is_empty() {
        bands.truncate(1);
        bands
    } else {
        active
    }
}
