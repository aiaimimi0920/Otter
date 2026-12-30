//! Sample complete document-space cells, never just the visible tile fragment.
use super::{MosaicError, Pixels, Point};
use crate::{
    crop_geometry::Rect,
    image_projection::{Projection, Sampling},
    viewport::checked_image_bytes,
};

pub struct Source<'a> {
    pixels: &'a [u8],
    size: (u32, u32),
    projection: Projection,
    clip: Rect,
    protected: Vec<Rect>,
}

fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let width = (a.x + a.width).min(b.x + b.width) - x;
    let height = (a.y + a.height).min(b.y + b.height) - y;
    (width > 0. && height > 0.).then_some(Rect {
        x,
        y,
        width,
        height,
    })
}

impl<'a> Source<'a> {
    pub fn new(
        pixels: &'a [u8],
        size: (u32, u32),
        mapping: Option<Projection>,
        frame: Option<Rect>,
    ) -> Option<Self> {
        if checked_image_bytes(size.0, size.1)? != pixels.len() {
            return None;
        }
        let natural = Rect {
            x: 0.,
            y: 0.,
            width: size.0.into(),
            height: size.1.into(),
        };
        let p = mapping.unwrap_or(Projection {
            source: natural,
            target: natural,
        });
        let Sampling::Region(projection) = Projection::clipped(p.source, p.target, size)? else {
            return None;
        };
        let clip = intersection(projection.target, frame.unwrap_or(projection.target))?;
        Some(Self {
            pixels,
            size,
            projection,
            clip,
            protected: Vec::new(),
        })
    }

    /// Refuse the entire sampling pass if the caller cannot bound all exclusions.
    pub fn protect(&mut self, bounds: Rect) -> Option<()> {
        if ![bounds.x, bounds.y, bounds.width, bounds.height]
            .iter()
            .all(|v| v.is_finite())
            || bounds.width <= 0.
            || bounds.height <= 0.
        {
            return None;
        }
        if let Some(r) = intersection(bounds, self.clip) {
            if self.protected.len() >= 128 {
                return None;
            }
            self.protected.push(r);
        }
        Some(())
    }

    pub fn generate(
        &self,
        width: u32,
        height: u32,
        cell: f32,
        origin: Point,
    ) -> Result<Pixels, MosaicError> {
        super::tile(width, height, cell, origin, |col, row, side| {
            let rect = Rect {
                x: f64::from(col) * side,
                y: f64::from(row) * side,
                width: side,
                height: side,
            };
            self.mean(rect).unwrap_or_else(|| super::color(col, row))
        })
    }

    fn mean(&self, cell: Rect) -> Option<[u8; 4]> {
        let r = intersection(cell, self.clip)?;
        let Projection {
            source: s,
            target: t,
        } = self.projection;
        // Keep entire source pixels inside the permitted area; never reach outside a crop.
        let x = |v: f64| (s.x + (v - t.x) * s.width / t.width).clamp(0., self.size.0 as f64);
        let y = |v: f64| (s.y + (v - t.y) * s.height / t.height).clamp(0., self.size.1 as f64);
        let clip = self.clip;
        let left = x(r.x).floor().max(x(clip.x).ceil()) as usize;
        let right = x(r.x + r.width).ceil().min(x(clip.x + clip.width).floor()) as usize;
        let top = y(r.y).floor().max(y(clip.y).ceil()) as usize;
        let bottom = y(r.y + r.height)
            .ceil()
            .min(y(clip.y + clip.height).floor()) as usize;
        // Bound pathological restored strengths and extreme downscales independently of tile count.
        if right <= left || bottom <= top || (right - left) * (bottom - top) > 1_048_576 {
            return None;
        }
        // A magnified source pixel may straddle several document cells. Protect its
        // entire footprint, not only the part inside the requested cell.
        let footprint = Rect {
            x: t.x + (left as f64 - s.x) * t.width / s.width,
            y: t.y + (top as f64 - s.y) * t.height / s.height,
            width: (right - left) as f64 * t.width / s.width,
            height: (bottom - top) as f64 * t.height / s.height,
        };
        if self
            .protected
            .iter()
            .any(|&p| intersection(footprint, p).is_some())
        {
            return None;
        }
        let stride = self.size.0 as usize * 4;
        let mut sum = [0u64; 4];
        for line in top..bottom {
            for pixel in
                self.pixels[line * stride + left * 4..line * stride + right * 4].chunks_exact(4)
            {
                for i in 0..4 {
                    sum[i] += u64::from(pixel[i]);
                }
            }
        }
        // PBGRA: normalize once by total coverage. Opaque paint prevents source-over
        // compositing from reintroducing the individual background pixels.
        let a = sum[3];
        if a == 0 {
            return Some([0; 4]);
        }
        let channel = |n: u64| ((n * 255 + a / 2) / a).min(255) as u8;
        Some([channel(sum[0]), channel(sum[1]), channel(sum[2]), 255])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixelate_uses_complete_cells_across_tiles_and_unpremultiplies_once() {
        let bytes = [0, 50, 0, 128, 0, 100, 0, 128, 0, 0, 0, 0, 10, 20, 30, 255];
        let src = Source::new(&bytes, (4, 1), None, None).unwrap();
        let tile = src.generate(2, 1, 2., Point { x: 1., y: 0. }).unwrap();
        assert_eq!(&tile[..], &[0, 149, 0, 255, 10, 20, 30, 255]);
    }
    #[test]
    fn pixelate_magnified_source_pixels_cannot_cross_a_mask() {
        let source = Rect {
            x: 0.,
            y: 0.,
            width: 1.,
            height: 1.,
        };
        let target = Rect {
            width: 8.,
            height: 8.,
            ..source
        };
        let mut src = Source::new(
            &[0, 169, 0, 255],
            (1, 1),
            Some(Projection { source, target }),
            None,
        )
        .unwrap();
        let origin = Point::default();
        assert_eq!(
            &src.generate(2, 2, 2., origin).unwrap()[..4],
            &[0, 169, 0, 255]
        );
        src.protect(Rect {
            x: 6.,
            y: 6.,
            ..source
        })
        .unwrap();
        assert_eq!(
            src.generate(2, 2, 2., origin).unwrap(),
            super::super::generate(2, 2, 2., origin).unwrap()
        );
    }

    #[test]
    fn pixelate_clips_projection_and_rejects_protected_cells_before_sampling() {
        let data = [
            255, 0, 0, 255, 0, 200, 0, 255, 0, 190, 0, 255, 0, 0, 255, 255,
        ];
        let source = Rect {
            x: 0.,
            y: 0.,
            width: 4.,
            height: 1.,
        };
        let target = Rect {
            width: 8.,
            ..source
        };
        let mut src = Source::new(
            &data,
            (4, 1),
            Some(Projection { source, target }),
            Some(Rect { x: 2., ..source }),
        )
        .unwrap();
        let origin = Point::default();
        let tile = src.generate(8, 1, 4., origin).unwrap();
        assert_eq!(&tile[..4], &[0, 200, 0, 255]);
        assert_eq!(&tile[16..20], &[0, 190, 0, 255]);
        src.protect(Rect {
            x: 3.,
            width: 0.1,
            ..source
        })
        .unwrap();
        let masked = src.generate(8, 1, 4., origin).unwrap();
        assert_eq!(
            &masked[..16],
            &super::super::generate(8, 1, 4., origin).unwrap()[..16]
        );
        assert_eq!(&masked[16..], &tile[16..]);
        assert!(Source::new(&data[..8], (4, 1), None, None).is_none());
    }
}
