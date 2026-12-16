//! Registered pixels are translated, never resized. Only vision context uses resampling.
use crate::{
    image_decode::Image,
    loom_image_task::{Fault, MAX_SIDE},
    pixels::{self, Pixels},
};

const GRIDS: [(&str, u32, u32); 14] = [
    ("1:1", 1024, 1024),
    ("1:4", 512, 2048),
    ("1:8", 352, 2816),
    ("2:3", 832, 1248),
    ("3:2", 1248, 832),
    ("3:4", 864, 1152),
    ("4:1", 2048, 512),
    ("4:3", 1152, 864),
    ("4:5", 895, 1120),
    ("5:4", 1120, 895),
    ("8:1", 2816, 352),
    ("9:16", 756, 1344),
    ("16:9", 1344, 756),
    ("21:9", 1493, 640),
];

pub(crate) fn valid_ratio(s: &str) -> bool {
    GRIDS.iter().any(|g| g.0 == s)
}
type Size = (u32, u32);

pub(crate) fn size(image: &Image) -> Size {
    (image.width, image.height)
}
pub(crate) fn validate(image: &Image) -> Result<(), Fault> {
    if image.width.min(image.height) == 0
        || image.width.max(image.height) > MAX_SIDE
        || crate::viewport::checked_image_bytes(image.width, image.height)
            != Some(image.pixels.len())
    {
        return Err(Fault::Invalid);
    }
    Ok(())
}
fn allocate((width, height): Size, fill: u8) -> Result<Image, Fault> {
    let n = crate::viewport::checked_image_bytes(width, height).ok_or(Fault::Limit)?;
    let lease = pixels::reserve(n).ok_or(Fault::Limit)?;
    Ok(Image {
        width,
        height,
        pixels: Pixels::from_reserved(vec![fill; n], lease),
    })
}
fn writable(image: &mut Image) -> Result<&mut [u8], Fault> {
    if image.pixels.as_mut_unique().is_none() {
        let lease = pixels::reserve(image.pixels.len()).ok_or(Fault::Limit)?;
        image.pixels = Pixels::from_reserved(image.pixels.to_vec(), lease);
    }
    image.pixels.as_mut_unique().ok_or(Fault::Invalid)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    pub ratio: &'static str,
    pub wire: Size,
    pub source: Size,
    pub origin: Size,
}

impl Grid {
    pub(crate) fn select(source: Size, is_mask: bool) -> Option<Self> {
        let (w, h) = source;
        if w.min(h) < 16 {
            return None;
        }
        let (ratio, width, height) = GRIDS
            .into_iter()
            .filter(|&(_, x, y)| x >= w && y >= h && (!is_mask || x.min(y) >= 512))
            .min_by_key(|&(_, x, y)| {
                let a = u64::from(x) * u64::from(h);
                let b = u64::from(y) * u64::from(w);
                a.abs_diff(b) * 1_000_000 / a.max(b)
            })?;
        Some(Self {
            ratio,
            wire: (width, height),
            source,
            origin: ((width - w) / 2, (height - h) / 2),
        })
    }

    pub(crate) fn registration(self) -> String {
        let (x, y) = self.origin;
        let (w, h) = self.source;
        let (a, b) = self.wire;
        format!(" Output {a}x{b}. Keep {w}x{h} content at ({x},{y}); ignore white padding. No crop, shift or resize.")
    }

    fn translate(self, image: &Image, pad: bool) -> Result<Image, Fault> {
        validate(image)?;
        let (from, to) = if pad {
            (self.source, self.wire)
        } else {
            (self.wire, self.source)
        };
        if size(image) != from {
            return Err(Fault::Invalid);
        }
        if from == to {
            return Ok(image.clone());
        }
        // Opaque white for the canvas and protected (alpha=255) for masks.
        let mut out = allocate(to, 255)?;
        let bytes = writable(&mut out)?;
        let stride = self.source.0 as usize * 4;
        for y in 0..self.source.1 {
            let wire = (((y + self.origin.1) * self.wire.0 + self.origin.0) * 4) as usize;
            let src = y as usize * stride;
            let (a, b) = if pad { (src, wire) } else { (wire, src) };
            bytes[b..b + stride].copy_from_slice(&image.pixels[a..a + stride]);
        }
        Ok(out)
    }
    pub(crate) fn pad(self, image: &Image) -> Result<Image, Fault> {
        self.translate(image, true)
    }
    pub(crate) fn pad_mask(self, mask: &Pixels) -> Result<Pixels, Fault> {
        Ok(self
            .pad(&Image {
                width: self.source.0,
                height: self.source.1,
                pixels: mask.clone(),
            })?
            .pixels)
    }
    pub(crate) fn unpad(self, image: &Image) -> Result<Image, Fault> {
        self.translate(image, false)
    }
}

pub(crate) fn restore(edited: &mut Image, base: &Image, mask: &Pixels) -> Result<(), Fault> {
    validate(edited)?;
    validate(base)?;
    if size(edited) != size(base) || mask.len() != base.pixels.len() {
        return Err(Fault::Invalid);
    }
    for ((dst, src), m) in writable(edited)?
        .chunks_exact_mut(4)
        .zip(base.pixels.chunks_exact(4))
        .zip(mask.chunks_exact(4))
    {
        if m[3] != 0 {
            dst.copy_from_slice(src);
        }
    }
    Ok(())
}

/// PBGRA source-over (right over left); do not multiply source RGB by alpha twice.
pub(crate) fn union(mut left: Image, right: &Image) -> Result<Image, Fault> {
    validate(&left)?;
    validate(right)?;
    if size(&left) != size(right) {
        return Err(Fault::Invalid);
    }
    for (dst, src) in writable(&mut left)?
        .chunks_exact_mut(4)
        .zip(right.pixels.chunks_exact(4))
    {
        let inv = 255 - u16::from(src[3]);
        for c in 0..4 {
            dst[c] = src[c].saturating_add(((u16::from(dst[c]) * inv + 127) / 255) as u8);
        }
    }
    Ok(left)
}

pub(crate) fn thumbnail(image: &Image, limit: u32) -> Result<Image, Fault> {
    validate(image)?;
    let (w, h) = size(image);
    let longest = w.max(h);
    if longest <= limit {
        return Ok(image.clone());
    }
    if limit == 0 {
        return Err(Fault::Invalid);
    }
    let (tw, th) = ((w * limit / longest).max(1), (h * limit / longest).max(1));
    let mut out = allocate((tw, th), 0)?;
    let bytes = writable(&mut out)?;
    // Average in premultiplied space; narrow strokes survive downsampling.
    for y in 0..th {
        for x in 0..tw {
            let mut sum = [0u32; 4];
            let mut n = 0;
            for sy in y * h / th..(y + 1) * h / th {
                for sx in x * w / tw..(x + 1) * w / tw {
                    let i = ((sy * w + sx) * 4) as usize;
                    for (v, &c) in sum.iter_mut().zip(&image.pixels[i..i + 4]) {
                        *v += u32::from(c);
                    }
                    n += 1;
                }
            }
            let i = ((y * tw + x) * 4) as usize;
            bytes[i..i + 4].copy_from_slice(&sum.map(|v| ((v + n / 2) / n) as u8));
        }
    }
    Ok(out)
}

/// Loom accepts six thumbnails, including the original. Pack the last two
/// outputs side by side for a six-output visual check instead of dropping one.
pub(crate) fn pair(a: &Image, b: &Image) -> Result<Image, Fault> {
    let mut out = allocate((384, 192), 0)?;
    let bytes = writable(&mut out)?;
    for (offset, src) in [(0, a), (192, b)] {
        let img = thumbnail(src, 192)?;
        for (y, row) in img.pixels.chunks_exact(img.width as usize * 4).enumerate() {
            let start = (y * 384 + offset) * 4;
            bytes[start..start + row.len()].copy_from_slice(row);
        }
    }
    Ok(out)
}
