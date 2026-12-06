//! Animation receives only opaque, already composited BGRA. Transparent GIF
//! index zero means "keep the previous displayed pixel", never hidden source RGB.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};
use std::collections::HashMap;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Layout,
    Budget,
    Cancelled,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}
pub struct Indexed {
    pub rect: Rect,
    pub palette: Vec<[u8; 3]>,
    pub indices: Pixels,
}
/// Padded video extent, not a rescale or an expansion of the capture region.
pub fn even_extent([w, h]: [u32; 2]) -> Option<[u32; 2]> {
    checked_image_bytes(w, h)?;
    let size = [w.checked_add(w % 2)?, h.checked_add(h % 2)?];
    checked_image_bytes(size[0], size[1])?;
    Some(size)
}
const MAX_PIXELS: usize = 3840 * 2160;

/// Verify every BGRA pixel has alpha 255 without inner-loop per-pixel branches.
pub fn opaque_bgra(pixels: &[u8]) -> bool {
    if pixels.len() % 4 != 0 {
        return false;
    }
    let mut chunks = pixels.chunks_exact(64);
    for chunk in &mut chunks {
        let mut mask = u32::MAX;
        for quad in chunk.chunks_exact(16) {
            mask &= u32::from_le_bytes([quad[3], quad[7], quad[11], quad[15]]);
        }
        if mask != u32::MAX {
            return false;
        }
    }
    chunks.remainder().chunks_exact(4).all(|p| p[3] == 255)
}

/// Locate changed bounds for frames already validated with `opaque_bgra`.
pub fn changed_bounds_opaque(
    size: [u16; 2],
    previous: Option<&[u8]>,
    current: &[u8],
    stop: impl Fn() -> bool,
) -> Result<Option<Rect>, Error> {
    let [w, h] = size.map(usize::from);
    let len = w
        .checked_mul(h)
        .filter(|&n| n != 0 && n <= MAX_PIXELS)
        .ok_or(Error::Layout)?
        * 4;
    if current.len() != len || previous.is_some_and(|p| p.len() != len) {
        return Err(Error::Layout);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    let Some(prev) = previous else {
        return Ok(Some(Rect {
            x: 0,
            y: 0,
            width: size[0],
            height: size[1],
        }));
    };
    let row_bytes = w * 4;
    let mut min = [w, h];
    let mut end = [0, 0];
    for (y, (cur_row, old_row)) in current
        .chunks_exact(row_bytes)
        .zip(prev.chunks_exact(row_bytes))
        .enumerate()
    {
        if stop() {
            return Err(Error::Cancelled);
        }
        if cur_row == old_row {
            continue;
        }
        min[1] = min[1].min(y);
        end[1] = y + 1;
        if min[0] > 0 {
            for x in 0..min[0] {
                let o = x * 4;
                if cur_row[o..o + 4] != old_row[o..o + 4] {
                    min[0] = x;
                    break;
                }
            }
        }
        if end[0] < w {
            for x in (end[0]..w).rev() {
                let o = x * 4;
                if cur_row[o..o + 4] != old_row[o..o + 4] {
                    end[0] = x + 1;
                    break;
                }
            }
        }
    }
    Ok((end[0] != 0).then(|| Rect {
        x: min[0] as u16,
        y: min[1] as u16,
        width: (end[0] - min[0]) as u16,
        height: (end[1] - min[1]) as u16,
    }))
}

/// Visit changed opaque pixels once. The returned bounds use canvas pixels.
pub fn changes(
    size: [u16; 2],
    previous: Option<&[u8]>,
    current: &[u8],
    stop: impl Fn() -> bool,
    mut changed: impl FnMut(&[u8]),
) -> Result<Option<Rect>, Error> {
    let [w, h] = size.map(usize::from);
    let len = w
        .checked_mul(h)
        .filter(|&n| n != 0 && n <= MAX_PIXELS)
        .ok_or(Error::Layout)?
        * 4;
    if current.len() != len || previous.is_some_and(|p| p.len() != len) {
        return Err(Error::Layout);
    }
    let mut min = [w, h];
    let mut end = [0, 0];
    for (y, row) in current.chunks_exact(w * 4).enumerate() {
        if stop() {
            return Err(Error::Cancelled);
        }
        // Most desktop motion changes only a few rows. Compare a whole scanline
        // instead of doing a bounds check and slice comparison per unchanged pixel.
        // The public caller may supply two identical *translucent* rows.
        if previous.is_some_and(|p| &p[y * row.len()..(y + 1) * row.len()] == row) {
            if !opaque_bgra(row) {
                return Err(Error::Layout);
            }
            continue;
        }
        for (x, p) in row.chunks_exact(4).enumerate() {
            if p[3] != 255 {
                return Err(Error::Layout);
            }
            let i = (y * w + x) * 4;
            if previous.is_some_and(|old| &old[i..i + 4] == p) {
                continue;
            }
            min = [min[0].min(x), min[1].min(y)];
            end = [end[0].max(x + 1), end[1].max(y + 1)];
            changed(p);
        }
    }
    Ok((end[0] != 0).then(|| Rect {
        x: min[0] as u16,
        y: min[1] as u16,
        width: (end[0] - min[0]) as u16,
        height: (end[1] - min[1]) as u16,
    }))
}
pub fn index(
    size: [u16; 2],
    previous: Option<&[u8]>,
    current: &[u8],
    stop: impl Fn() -> bool,
) -> Result<Option<Indexed>, Error> {
    let mut exact = HashMap::new();
    let mut palette = vec![[0, 0, 0]];
    let mut cube = false;
    let mut grayscale = true;
    let (mut low, mut high) = ([255u8; 3], [0u8; 3]);
    let rect = changes(size, previous, current, &stop, |p| {
        let rgb = [p[2], p[1], p[0]];
        grayscale &= rgb[0] == rgb[1] && rgb[1] == rgb[2];
        for k in 0..3 {
            low[k] = low[k].min(rgb[k]);
            high[k] = high[k].max(rgb[k]);
        }
        if !cube {
            if !exact.contains_key(&rgb) {
                if palette.len() == 256 {
                    cube = true;
                } else {
                    exact.insert(rgb, palette.len() as u8);
                    palette.push(rgb);
                }
            }
        }
    })?;
    let Some(rect) = rect else {
        return Ok(None);
    };
    let w = usize::from(size[0]);
    let min = [usize::from(rect.x), usize::from(rect.y)];
    let end = [
        min[0] + usize::from(rect.width),
        min[1] + usize::from(rect.height),
    ];
    if cube && grayscale {
        // All 256 gray values occur in the delta, but index 0 is transparent.
        // Merge just the two middle shades; retain opaque black and white.
        palette.truncate(1);
        exact.clear();
        for v in 0..=255u8 {
            if v != 128 {
                palette.push([v; 3]);
            }
            exact.insert([v; 3], (palette.len() - 1) as u8);
        }
        cube = false;
    } else if cube {
        palette.truncate(1);
        // Fit the dither cube to the changed pixels, not the entire RGB gamut.
        let color = |k: usize, i: u16, steps: u16| {
            low[k] + ((u16::from(high[k] - low[k]) * i + steps / 2) / steps) as u8
        };
        for r in 0..6 {
            for g in 0..7 {
                for b in 0..6 {
                    palette.push([color(0, r, 5), color(1, g, 6), color(2, b, 5)]);
                }
            }
        }
    }
    let rw = end[0] - min[0];
    let rh = end[1] - min[1];
    let mut lease = pixels::reserve(rw * rh).ok_or(Error::Budget)?;
    let mut indices = Vec::new();
    indices
        .try_reserve_exact(rw * rh)
        .map_err(|_| Error::Budget)?;
    if !lease.grow_to(indices.capacity()) {
        return Err(Error::Budget);
    }
    for y in min[1]..end[1] {
        if stop() {
            return Err(Error::Cancelled);
        }
        for x in min[0]..end[0] {
            let i = (y * w + x) * 4;
            let p = &current[i..i + 4];
            let n = if previous.is_some_and(|old| &old[i..i + 4] == p) {
                0
            } else if cube {
                // Anchor ordered dithering to the canvas, not to a moving dirty rectangle.
                const BAYER: [[usize; 4]; 4] =
                    [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
                let level = |k: usize, v: u8, steps: usize| {
                    let span = usize::from(high[k] - low[k]).max(1);
                    (usize::from(v - low[k]) * steps * 32 + (2 * BAYER[y % 4][x % 4] + 1) * span)
                        / (span * 32)
                };
                (1 + level(0, p[2], 5) * 42 + level(1, p[1], 6) * 6 + level(2, p[0], 5)) as u8
            } else {
                exact[&[p[2], p[1], p[0]]]
            };
            indices.push(n);
        }
    }
    Ok(Some(Indexed {
        rect,
        palette,
        indices: Pixels::from_reserved(indices, lease),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dirty_bounds_keep_transparent_holes_and_exact_opaque_black() {
        let old = [14, 17, 21, 255].repeat(20);
        let mut next = old.clone();
        next[24..28].copy_from_slice(&[0, 0, 0, 255]);
        next[52..56].copy_from_slice(&[2, 3, 4, 255]);
        let d = index([5, 4], Some(&old), &next, || false).unwrap().unwrap();
        assert_eq!(
            d.rect,
            Rect {
                x: 1,
                y: 1,
                width: 3,
                height: 2
            }
        );
        assert_eq!(&*d.indices, &[1, 0, 0, 0, 0, 2]);
        assert_eq!(d.palette, [[0, 0, 0], [0, 0, 0], [4, 3, 2]]);
        assert!(index([5, 4], Some(&next), &next, || false)
            .unwrap()
            .is_none());
        assert!(matches!(
            index([5, 4], None, &next, || true),
            Err(Error::Cancelled)
        ));
        next[3] = 0;
        assert!(matches!(
            index([5, 4], None, &next, || false),
            Err(Error::Layout)
        ));
        assert!(matches!(
            index([5, 4], Some(&next), &next, || false),
            Err(Error::Layout)
        ));
    }
    #[test]
    fn odd_extent_and_palette_overflow_are_bounded() {
        for (size, out) in [
            ([1, 1], Some([2, 2])),
            ([63, 30], Some([64, 30])),
            ([64, 32], Some([64, 32])),
            ([0, 1], None),
            ([u32::MAX, 2], None),
        ] {
            assert_eq!(even_extent(size), out);
        }
        let data: Vec<_> = (0..512u16)
            .flat_map(|n| [n as u8, (n >> 8) as u8, 255, 255])
            .collect();
        let d = index([32, 16], None, &data, || false).unwrap().unwrap();
        assert_eq!(d.palette.len(), 253);
        assert_eq!(d.indices.len(), 512);
        assert!(d
            .indices
            .iter()
            .all(|&i| i > 0 && usize::from(i) < d.palette.len()));
    }
    #[test]
    fn overflow_palette_preserves_narrow_range_detail() {
        let data: Vec<_> = (0..512)
            .flat_map(|i| [96 + (i % 32) as u8, 100 + (i / 32) as u8, 117, 255])
            .collect();
        let d = index([32, 16], None, &data, || false).unwrap().unwrap();
        assert_eq!(d.indices.len(), 512);
        for (&i, p) in d.indices.iter().zip(data.chunks_exact(4)) {
            let [r, g, b] = d.palette[usize::from(i)];
            assert!(i != 0 && r == 117 && g.abs_diff(p[1]) <= 3 && b.abs_diff(p[0]) <= 7);
        }
    }
    #[test]
    fn opaque_bgra_and_changed_bounds_opaque_match_changes_across_patterns() {
        let mut frame = [10, 20, 30, 255].repeat(23);
        assert!(opaque_bgra(&frame));
        assert!(!opaque_bgra(&[1, 2, 3]));
        for idx in [0usize, 15, 16, 22] {
            frame[idx * 4 + 3] = 254;
            assert!(!opaque_bgra(&frame), "alpha index {idx}");
            frame[idx * 4 + 3] = 255;
        }

        let base = [5, 6, 7, 255].repeat(16 * 8);
        assert_eq!(
            changed_bounds_opaque([16, 8], None, &base, || false).unwrap(),
            Some(Rect {
                x: 0,
                y: 0,
                width: 16,
                height: 8
            })
        );
        assert_eq!(
            changed_bounds_opaque([16, 8], Some(&base), &base, || false).unwrap(),
            None
        );
        let mut next = base.clone();
        next[(1 * 16 + 12) * 4] = 99;
        next[(4 * 16 + 2) * 4 + 1] = 88;
        next[(4 * 16 + 7) * 4 + 2] = 77;
        next[(6 * 16 + 9) * 4] = 66;
        let expected = Some(Rect {
            x: 2,
            y: 1,
            width: 11,
            height: 6,
        });
        assert_eq!(
            changes([16, 8], Some(&base), &next, || false, |_| {}).unwrap(),
            expected
        );
        assert_eq!(
            changed_bounds_opaque([16, 8], Some(&base), &next, || false).unwrap(),
            expected
        );
    }
}
