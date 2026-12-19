//! Canvas-space compositing shared by APNG and GIF; rectangle math is checked at admission.
use crate::anim_sequence::{invalid, RasterBudget};
use otter_core::pixels::Pixels;
use std::io;

#[derive(Clone, Copy)]
pub(crate) struct Area {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    width: usize,
}

impl Area {
    pub fn new(canvas: [u32; 2], origin: [u32; 2], size: [u32; 2]) -> io::Result<Self> {
        if (0..2).any(|i| {
            size[i] == 0
                || origin[i]
                    .checked_add(size[i])
                    .is_none_or(|end| end > canvas[i])
        }) {
            return Err(invalid("Animation frame outside canvas"));
        }
        Ok(Self {
            origin,
            size,
            width: canvas[0] as usize,
        })
    }

    pub fn row(self, y: usize) -> std::ops::Range<usize> {
        let start = ((self.origin[1] as usize + y) * self.width + self.origin[0] as usize) * 4;
        start..start + self.size[0] as usize * 4
    }

    pub fn fill(self, pixels: &mut [u8], color: [u8; 4]) {
        for y in 0..self.size[1] as usize {
            for dst in pixels[self.row(y)].chunks_exact_mut(4) {
                dst.copy_from_slice(&color);
            }
        }
    }
}

/// Positions visited by PNG scanlines in a frame rectangle, including empty Adam7 passes.
pub(crate) fn scanlines(
    [w, h]: [u32; 2],
    adam7: bool,
) -> impl Iterator<Item = (usize, usize, usize)> {
    const ADAM7: &[(usize, usize, usize, usize)] = &[
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let passes = if adam7 { ADAM7 } else { &[(0, 0, 1, 1)] };
    passes
        .iter()
        .filter(move |&&(x, _, _, _)| x < w as usize)
        .flat_map(move |&(x, y, dx, dy)| (y..h as usize).step_by(dy).map(move |y| (y, x, dx)))
}

pub(crate) fn pbgra(c: &[u8]) -> [u8; 4] {
    let a = c[3];
    let mul = |v: u8| ((u32::from(v) * u32::from(a) + 127) / 255) as u8;
    [mul(c[2]), mul(c[1]), mul(c[0]), a]
}

pub(crate) fn over(dst: &mut [u8], src: &[u8]) {
    let remain = 255 - u16::from(src[3]);
    for (dst, src) in dst.iter_mut().zip(src) {
        *dst = (u16::from(*src) + (u16::from(*dst) * remain + 127) / 255).min(255) as u8;
    }
}

/// Restore-previous does not mutate the baseline. Unrequested restore-previous frames
/// still consume/validate their compressed stream, but need no full-frame copy.
#[inline(never)]
pub(crate) fn present(
    budget: &RasterBudget,
    canvas: &mut Pixels,
    keep: bool,
    previous: bool,
    draw: &mut dyn FnMut(Option<&mut [u8]>) -> io::Result<()>,
) -> io::Result<Option<Pixels>> {
    let bytes = canvas.len();
    if previous {
        if keep {
            return budget
                .raster(bytes, |out| {
                    out.copy_from_slice(canvas);
                    draw(Some(out))
                })
                .map(Some);
        }
        draw(None)?;
    } else {
        draw(Some(
            canvas.as_mut_unique().expect("private decoder canvas"),
        ))?;
        if keep {
            return budget
                .raster(bytes, |out| {
                    out.copy_from_slice(canvas);
                    Ok(())
                })
                .map(Some);
        }
    }
    Ok(None)
}
