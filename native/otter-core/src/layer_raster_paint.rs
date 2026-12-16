//! Layer-local mutations are copy-on-write. Bound input length and brush work independently.
use super::*;

impl Plane {
    /// Share the exact centered pixel grid between the interactive D2D preview and commit.
    pub fn transformed_grid(&self, rotation: bool, percent: u32) -> Outcome<(Size, Position)> {
        if !self.valid() || !(1..=1600).contains(&percent) {
            return Err(LayerError::Invalid);
        }
        let (w, h) = self.size;
        let scale = |v: u32| ((v * percent + 50) / 100).max(1);
        let size = if rotation {
            (h, w)
        } else {
            (scale(w), scale(h))
        };
        let offset = (
            self.offset.0 + (w as i32 - size.0 as i32).div_euclid(2),
            self.offset.1 + (h as i32 - size.1 as i32).div_euclid(2),
        );
        if offset.0.unsigned_abs() > 65536 || offset.1.unsigned_abs() > 65536 {
            return Err(LayerError::Invalid);
        }
        checked_image_bytes(size.0, size.1).ok_or(LayerError::Invalid)?;
        Ok((size, offset))
    }

    /// Nearest sampling preserves hard edges, registered holes and premultiplied samples.
    pub fn transformed(&self, rotation: bool, percent: u32) -> Outcome<Self> {
        let (size, offset) = self.transformed_grid(rotation, percent)?;
        let (w, h) = self.size;
        let mut pixels = blank(size)?;
        let out = pixels.as_mut_unique().unwrap();
        for y in 0..size.1 {
            for x in 0..size.0 {
                let (sx, sy) = if rotation {
                    (y, h - 1 - x)
                } else {
                    (x * w / size.0, y * h / size.1)
                };
                let src = ((sy * w + sx) * 4) as usize;
                let dst = ((y * size.0 + x) * 4) as usize;
                out[dst..dst + 4].copy_from_slice(&self.pixels[src..src + 4]);
            }
        }
        Ok(Self {
            size,
            offset,
            pixels,
        })
    }
    pub fn painted(
        &self,
        points: &[Position],
        radius: u32,
        color: Option<[u8; 4]>,
    ) -> Outcome<Self> {
        if !self.valid()
            || !(1..=128).contains(&radius)
            || !(1..=8192).contains(&points.len())
            || points
                .iter()
                .any(|&(x, y)| x.unsigned_abs() > 65536 || y.unsigned_abs() > 65536)
            || color.is_some_and(|p| p[..3].iter().any(|&v| v > p[3]))
        {
            return Err(LayerError::Invalid);
        }
        let mut pixels = blank(self.size)?;
        let out = pixels.as_mut_unique().unwrap();
        out.copy_from_slice(&self.pixels);
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        let r = radius as i32;
        let mut last = points[0];
        let mut budget = 64u64 * 1024 * 1024;
        let mut changed = false;
        for &p in points {
            let len = p.0.abs_diff(last.0).max(p.1.abs_diff(last.1));
            let steps = len.div_ceil((radius / 3).max(1)).max(1);
            budget = budget
                .checked_sub(u64::from(steps) * u64::from(2 * radius + 1).pow(2))
                .ok_or(LayerError::Budget)?;
            for i in 1..=steps {
                let lerp = |a: i32, b: i32| a + ((b - a) as i64 * i as i64 / steps as i64) as i32;
                let x = lerp(last.0, p.0) - self.offset.0;
                let y = lerp(last.1, p.1) - self.offset.1;
                for sy in (y - r).max(0)..=(y + r).min(h - 1) {
                    let dx = ((r * r - (sy - y).pow(2)) as f64).sqrt() as i32;
                    let left = (x - dx).max(0);
                    let right = (x + dx + 1).min(w);
                    if right <= left {
                        continue;
                    }
                    for pixel in out[(sy * w + left) as usize * 4..(sy * w + right) as usize * 4]
                        .chunks_exact_mut(4)
                    {
                        let new = color.unwrap_or([0; 4]);
                        if pixel != new {
                            pixel.copy_from_slice(&new);
                            changed = true;
                        }
                    }
                }
            }
            last = p;
        }
        if !changed {
            return Err(LayerError::Empty);
        }
        Ok(Self {
            pixels,
            ..self.clone()
        })
    }
    /// In the editing protocol transparent means selected. Never carry the mask's RGB into the copied content.
    pub fn selected_pixels(&self, mask: &Pixels) -> Outcome<Self> {
        if !self.valid() || mask.len() != self.pixels.len() {
            return Err(LayerError::Invalid);
        }
        let mut pixels = blank(self.size)?;
        for ((s, m), d) in self
            .pixels
            .chunks_exact(4)
            .zip(mask.chunks_exact(4))
            .zip(pixels.as_mut_unique().unwrap().chunks_exact_mut(4))
        {
            match m[3] {
                0 if s[3] != 0 => d.copy_from_slice(s),
                0 | 255 => {}
                _ => return Err(LayerError::Invalid),
            }
        }
        Self {
            pixels,
            ..self.clone()
        }
        .trimmed()
    }
}
