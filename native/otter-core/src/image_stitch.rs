//! Stitch already-flattened PBGRA inputs. No document, editor, clipboard or
//! compressed image can enter this layer. Returned pixels retain their lease.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Horizontal,
    Vertical,
    Grid,
}
pub struct Flat {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
}
#[derive(Clone, Copy)]
pub struct Options {
    pub layout: Layout,
    pub fit: bool,
    pub gap: u32,
    pub background: [u8; 3],
}
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Invalid,
    Budget,
    Cancelled,
}

impl Options {
    pub fn compose(self, inputs: &[Flat], stopped: impl Fn() -> bool) -> Result<Flat, Failure> {
        if !(2..=16).contains(&inputs.len()) || self.gap > 64 {
            return Err(Failure::Invalid);
        }
        let mut max_w = 0;
        let mut max_h = 0;
        for f in inputs {
            if checked_image_bytes(f.width, f.height) != Some(f.pixels.len()) {
                return Err(Failure::Invalid);
            }
            max_w = max_w.max(f.width);
            max_h = max_h.max(f.height);
        }
        let n = inputs.len();
        let cols = match self.layout {
            Layout::Horizontal => n,
            Layout::Vertical => 1,
            Layout::Grid => (n as f64).sqrt().ceil() as usize,
        };
        let rows = n.div_ceil(cols);
        let mut widths = vec![0u32; cols];
        let mut heights = vec![0u32; rows];
        let scale = |v: u32, to: u32, from: u32| {
            u32::try_from(
                ((u64::from(v) * u64::from(to) + u64::from(from) / 2) / u64::from(from)).max(1),
            )
            .map_err(|_| Failure::Budget)
        };
        let mut sizes = Vec::with_capacity(n);
        for (i, f) in inputs.iter().enumerate() {
            let size = match (self.layout, self.fit) {
                (Layout::Horizontal, true) => (scale(f.width, max_h, f.height)?, max_h),
                (Layout::Vertical, true) => (max_w, scale(f.height, max_w, f.width)?),
                (Layout::Grid, true)
                    if u64::from(f.width) * u64::from(max_h)
                        > u64::from(f.height) * u64::from(max_w) =>
                {
                    (max_w, scale(f.height, max_w, f.width)?)
                }
                (Layout::Grid, true) => (scale(f.width, max_h, f.height)?, max_h),
                _ => (f.width, f.height),
            };
            widths[i % cols] = widths[i % cols].max(size.0);
            heights[i / cols] = heights[i / cols].max(size.1);
            sizes.push(size);
        }
        let positions = |lengths: &[u32]| -> Result<(_, u32), Failure> {
            let mut positions = Vec::with_capacity(lengths.len());
            let mut total = 0u32;
            for (i, &len) in lengths.iter().enumerate() {
                if i != 0 {
                    total = total.checked_add(self.gap).ok_or(Failure::Budget)?;
                }
                positions.push(total);
                total = total.checked_add(len).ok_or(Failure::Budget)?;
            }
            Ok((positions, total))
        };
        let (xs, width) = positions(&widths)?;
        let (ys, height) = positions(&heights)?;
        let bytes = checked_image_bytes(width, height).ok_or(Failure::Budget)?;
        if stopped() {
            return Err(Failure::Cancelled);
        }
        let mut lease = pixels::reserve(bytes).ok_or(Failure::Budget)?;
        let mut out = Vec::new();
        out.try_reserve_exact(bytes).map_err(|_| Failure::Budget)?;
        if !lease.grow_to(out.capacity()) {
            return Err(Failure::Budget);
        }
        let [b, g, r] = self.background;
        for _ in 0..height {
            if stopped() {
                return Err(Failure::Cancelled);
            }
            for _ in 0..width {
                out.extend_from_slice(&[b, g, r, 255])
            }
        }
        for (i, (f, (w, h))) in inputs.iter().zip(sizes).enumerate() {
            let x = xs[i % cols] + (widths[i % cols] - w) / 2;
            let y = ys[i / cols] + (heights[i / cols] - h) / 2;
            for dy in 0..h {
                if stopped() {
                    return Err(Failure::Cancelled);
                }
                let sy = u64::from(dy) * u64::from(f.height) / u64::from(h);
                for dx in 0..w {
                    let sx = u64::from(dx) * u64::from(f.width) / u64::from(w);
                    let at = ((sy * u64::from(f.width) + sx) * 4) as usize;
                    let to =
                        ((u64::from(y + dy) * u64::from(width) + u64::from(x + dx)) * 4) as usize;
                    let alpha = 255 - u16::from(f.pixels[at + 3]);
                    for k in 0..3 {
                        out[to + k] = f.pixels[at + k].saturating_add(
                            ((u16::from(self.background[k]) * alpha + 127) / 255) as u8,
                        );
                    }
                }
            }
        }
        Ok(Flat {
            width,
            height,
            pixels: Pixels::from_reserved(out, lease),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn flat(w: u32, h: u32, p: [u8; 4]) -> Flat {
        Flat {
            width: w,
            height: h,
            pixels: p.repeat((w * h) as usize).into(),
        }
    }
    #[test]
    fn equal_height_and_original_grid_keep_sources_spacing_and_pixels() {
        let inputs = [flat(1, 1, [0, 0, 128, 128]), flat(2, 2, [9, 7, 1, 255])];
        let mut o = Options {
            layout: Layout::Horizontal,
            fit: true,
            gap: 1,
            background: [255, 255, 255],
        };
        let f = o.compose(&inputs, || false).unwrap();
        assert_eq!((f.width, f.height), (5, 2));
        for row in f.pixels.chunks_exact(20) {
            assert_eq!(&row[..8], &[127, 127, 255, 255].repeat(2));
            assert_eq!(&row[8..12], &[255; 4]);
            assert_eq!(&row[12..], &[9, 7, 1, 255].repeat(2));
        }
        o.layout = Layout::Grid;
        o.fit = false;
        let f = o.compose(&inputs, || false).unwrap();
        assert_eq!((f.width, f.height), (4, 2));
        assert_eq!(&inputs[0].pixels[..], &[0, 0, 128, 128]);
    }
    #[test]
    fn invalid_dimensions_cancel_and_unadmitted_output_fail_before_publish() {
        let o = Options {
            layout: Layout::Vertical,
            fit: true,
            gap: 0,
            background: [0; 3],
        };
        let inputs = [flat(1, 1000, [0; 4]), flat(2000, 1, [0; 4])];
        assert_eq!(o.compose(&inputs, || false).err(), Some(Failure::Budget));
        assert_eq!(o.compose(&[], || false).err(), Some(Failure::Invalid));
        assert_eq!(
            o.compose(&[flat(4, 4, [0; 4]), flat(5, 5, [0; 4])], || true)
                .err(),
            Some(Failure::Cancelled)
        );
    }
}
