//! Deterministic, bounded clustering of already composited premultiplied BGRA.
use crate::{color_format::Format, wcag_contrast::linear_srgb};

#[path = "palette_oklab_assignment.rs"]
mod assignment;
use assignment::{distance, fit, nearest, Assignment};

const AXIS: usize = 128;
const CLUSTERS: usize = 8;
type Lab = [f32; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Swatch {
    pub rgb: [u8; 3],
    pub percent: u8,
    pub share_permille: u16,
}

#[derive(Clone)]
pub struct Palette {
    pub swatches: Vec<Swatch>,
    centers: Vec<Lab>,
    linear: [f32; 256],
}

#[derive(Clone, Copy, Default)]
struct Cluster {
    lab: Lab,
    count: usize,
}

pub const SAMPLE_BYTES: usize =
    AXIS * AXIS * (size_of::<u32>() + size_of::<Lab>() + size_of::<f32>());

fn rgb(pixel: &[u8]) -> Option<[u8; 3]> {
    if pixel[3] == 255 {
        return Some([pixel[2], pixel[1], pixel[0]]);
    }
    let a = u32::from(pixel[3]);
    (a >= 32).then(|| {
        [pixel[2], pixel[1], pixel[0]].map(|v| ((u32::from(v) * 255 + a / 2) / a).min(255) as u8)
    })
}

fn unpack_rgb(key: u32) -> [u8; 3] {
    let [_, r, g, b] = key.to_be_bytes();
    [r, g, b]
}

fn lab(rgb: [u8; 3], linear: &[f32; 256]) -> Lab {
    let [r, g, b] = rgb.map(|channel| linear[channel as usize]);
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}

impl Palette {
    pub fn classify(&self, pixel: &[u8]) -> u8 {
        rgb(pixel).map_or(255, |rgb| {
            nearest(lab(rgb, &self.linear), &self.centers).0 as u8
        })
    }

    pub fn css(&self) -> String {
        use std::fmt::Write;
        let mut css = String::from(":root {\n");
        for (i, s) in self.swatches.iter().enumerate() {
            let _ = writeln!(
                css,
                "  --otter-color-{}: {};",
                i + 1,
                Format::Hex.describe(s.rgb)
            );
        }
        css.push('}');
        css
    }
}

pub fn extract_top_palette(
    data: &[u8],
    width: usize,
    height: usize,
    stride: usize,
) -> Option<Palette> {
    if stride < width.checked_mul(4)? || data.len() < height.checked_mul(stride)? {
        return None;
    }
    let (nx, ny) = (width.min(AXIS), height.min(AXIS));
    let mut colors = Vec::with_capacity(nx * ny);
    let mut columns = [0; AXIS];
    for (x, offset) in columns[..nx].iter_mut().enumerate() {
        *offset = x * width / nx * 4;
    }
    for y in 0..ny {
        let row = y * height / ny * stride;
        for &column in &columns[..nx] {
            let offset = row + column;
            // Sort integer keys while preserving the original lexicographic RGB order.
            colors.extend(
                rgb(&data[offset..offset + 4]).map(|[r, g, b]| u32::from_be_bytes([0, r, g, b])),
            );
        }
    }
    crate::sort::u32s(&mut colors);
    let seed = colors.chunk_by(|a, b| a == b).max_by_key(|run| run.len())?[0];
    let linear = std::array::from_fn(|i| linear_srgb(i as u8) as f32);
    let seed = unpack_rgb(seed);
    let seed_lab = lab(seed, &linear);
    if colors[0] == colors[colors.len() - 1] {
        return Some(Palette {
            swatches: vec![Swatch {
                rgb: seed,
                percent: 100,
                share_permille: 1000,
            }],
            centers: vec![seed_lab],
            linear,
        });
    }
    let mut samples = Vec::with_capacity(colors.len());
    for run in colors.chunk_by(|a, b| a == b) {
        samples.resize(samples.len() + run.len(), lab(unpack_rgb(run[0]), &linear));
    }
    let mut clusters: Vec<_> = fit(&samples, seed_lab)
        .into_iter()
        .filter(|c| c.count != 0)
        .collect();
    rank(&mut clusters, |c| c.count);
    while clusters.len() > 2 && clusters.last()?.count * 200 < samples.len() {
        let c = clusters.pop()?;
        let i = (0..clusters.len()).min_by(|&i, &j| {
            distance(c.lab, clusters[i].lab).total_cmp(&distance(c.lab, clusters[j].lab))
        })?;
        absorb(&mut clusters[i], c);
        rank(&mut clusters, |c| c.count);
    }
    for i in 0..clusters.len() {
        let mut j = i + 1;
        while j < clusters.len() {
            if distance(clusters[i].lab, clusters[j].lab) < 0.042_f32.powi(2) {
                let c = clusters.remove(j);
                absorb(&mut clusters[i], c);
            } else {
                j += 1;
            }
        }
    }
    rank(&mut clusters, |c| c.count);
    clusters.truncate(6);
    let percent = shares(&clusters, 100);
    let permille = shares(&clusters, 1000);
    let centers: Vec<_> = clusters.iter().map(|c| c.lab).collect();
    let assignment = Assignment::new(&centers);
    let mut representatives = [(0, f32::INFINITY); 6];
    for (sample, &p) in samples.iter().enumerate() {
        let (i, d) = assignment.closest(p);
        if d < representatives[i].1 {
            representatives[i] = (sample, d);
        }
    }
    let swatches = centers
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let sample = if representatives[i].1.is_finite() {
                representatives[i].0
            } else {
                (0..samples.len())
                    .min_by(|&a, &b| distance(c, samples[a]).total_cmp(&distance(c, samples[b])))
                    .unwrap()
            };
            Swatch {
                rgb: unpack_rgb(colors[sample]),
                percent: percent[i] as u8,
                share_permille: permille[i],
            }
        })
        .collect();
    Some(Palette {
        swatches,
        centers,
        linear,
    })
}

// At most eight clusters or six remainders. Insert after equal keys: their
// order decides both which colors survive a merge and who gets the last unit.
fn rank<T: Copy>(items: &mut [T], weight: impl Fn(&T) -> usize) {
    debug_assert!(items.len() <= CLUSTERS);
    for i in 1..items.len() {
        let item = items[i];
        let key = weight(&item);
        let mut j = i;
        while j > 0 && weight(&items[j - 1]) < key {
            items[j] = items[j - 1];
            j -= 1;
        }
        items[j] = item;
    }
}

fn absorb(target: &mut Cluster, c: Cluster) {
    let count = target.count + c.count;
    let weight = c.count as f32 / count as f32;
    for (old, new) in target.lab.iter_mut().zip(c.lab) {
        *old += (new - *old) * weight;
    }
    target.count = count;
}

fn shares(clusters: &[Cluster], scale: usize) -> [u16; 6] {
    let total: usize = clusters.iter().map(|c| c.count).sum();
    let mut shares = [0; 6];
    let mut remainders = [(0, 0); 6];
    for (i, c) in clusters.iter().enumerate() {
        shares[i] = (c.count * scale / total) as u16;
        remainders[i] = (i, c.count * scale % total);
    }
    let left = scale - shares.iter().map(|&n| usize::from(n)).sum::<usize>();
    rank(&mut remainders[..clusters.len()], |&(_, r)| r);
    for &(i, _) in &remainders[..left] {
        shares[i] += 1;
    }
    shares
}

#[cfg(test)]
#[path = "palette_oklab_tests.rs"]
mod tests;
