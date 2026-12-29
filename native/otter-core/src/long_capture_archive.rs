//! Cold history owns immutable world-aligned strips or tiles. Never keep a chain
//! of references to entire predecessor frames or discard changed overlap pixels.
use super::{AtomicBool, Error, Frame, Pixels, SpatialFrame};
use std::{
    borrow::Cow,
    sync::{atomic::Ordering, Arc},
};

#[derive(Debug)]
pub(super) struct Grid {
    x: AxisGrid,
    y: AxisGrid,
    tiles: Vec<Pixels>,
}

#[derive(Debug, Clone, Copy)]
struct AxisGrid {
    len: u32,
    step: u32,
    pad: u32,
}
impl AxisGrid {
    fn new(start: i64, len: u32, step: u32) -> Self {
        Self {
            len,
            step,
            pad: start.rem_euclid(i64::from(step)) as u32,
        }
    }
    fn count(self) -> u32 {
        (self.len + self.pad).div_ceil(self.step)
    }
    fn at(self, i: u32) -> u32 {
        (i + self.pad) / self.step
    }
    fn span(self, i: u32) -> (u32, u32) {
        let lo = (i * self.step).saturating_sub(self.pad);
        let hi = ((i + 1) * self.step - self.pad).min(self.len);
        (lo, hi - lo)
    }
}
impl Grid {
    fn tile(&self, x: u32, y: u32) -> &Pixels {
        &self.tiles[(y * self.x.count() + x) as usize]
    }
    fn matching(&self, x: i64, y: i64, w: u32, h: u32) -> Option<&Pixels> {
        if x < 0 || y < 0 || x >= i64::from(self.x.len) || y >= i64::from(self.y.len) {
            return None;
        }
        let (i, j) = (self.x.at(x as u32), self.y.at(y as u32));
        (self.x.span(i) == (x as u32, w) && self.y.span(j) == (y as u32, h))
            .then(|| self.tile(i, j))
    }
    fn run(&self, x: u32, y: u32) -> &[u8] {
        let (i, j) = (self.x.at(x), self.y.at(y));
        let (x0, w) = self.x.span(i);
        let row = (y - self.y.span(j).0) * w;
        &self.tile(i, j)[((row + x - x0) * 4) as usize..((row + w) * 4) as usize]
    }
}

fn pack(
    history: &[SpatialFrame],
    item: &SpatialFrame,
    vertical: bool,
    cancel: &AtomicBool,
) -> Option<Grid> {
    let f = &item.frame;
    let x = if vertical {
        AxisGrid::new(0, f.width, f.width)
    } else {
        AxisGrid::new(item.x, f.width, 96)
    };
    let y = AxisGrid::new(item.y, f.height, if vertical { 16 } else { 32 });
    let mut tiles = Vec::new();
    tiles
        .try_reserve_exact((x.count() * y.count()) as usize)
        .ok()?;
    // A bounded neighborhood includes nearby turns of a serpentine sweep.
    let nearby: Vec<_> = history
        .iter()
        .rev()
        .take(16)
        .filter_map(|old| {
            Some((
                old.frame.archive.as_deref()?,
                item.x - old.x,
                item.y - old.y,
            ))
        })
        .collect();
    for j in 0..y.count() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let (top, h) = y.span(j);
        for i in 0..x.count() {
            let (left, w) = x.span(i);
            let rows = || {
                (top..top + h).map(|r| {
                    let start = ((r * f.width + left) * 4) as usize;
                    &f.pixels[start..start + (w * 4) as usize]
                })
            };
            let shared = nearby.iter().find_map(|(grid, dx, dy)| {
                let candidate = grid.matching(dx + i64::from(left), dy + i64::from(top), w, h)?;
                rows()
                    .eq(candidate.chunks_exact(w as usize * 4))
                    .then(|| candidate.clone())
            });
            if let Some(tile) = shared {
                tiles.push(tile);
                continue;
            }
            let len = (w * h * 4) as usize;
            let mut lease = crate::pixels::reserve(len)?;
            let mut data = Vec::new();
            data.try_reserve_exact(len).ok()?;
            if !lease.grow_to(data.capacity()) {
                return None;
            }
            for row in rows() {
                data.extend_from_slice(row);
            }
            tiles.push(Pixels::from_reserved(data, lease));
        }
    }
    Some(Grid { x, y, tiles })
}

pub(super) fn freeze(frames: &mut [SpatialFrame], vertical: bool, cancel: &AtomicBool) {
    // Retry one older cold frame in addition to the new candidate. Keep the
    // four live frames contiguous and bound packing work per admission.
    let Some(i) = frames.len().checked_sub(5) else {
        return;
    };
    let retry = frames[..i]
        .iter()
        .position(|f| f.frame.archive.is_none() && f.frame.pixels.len() >= 65536);
    for i in [Some(i), retry].into_iter().flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let (history, rest) = frames.split_at_mut(i);
        let item = &mut rest[0];
        if item.frame.archive.is_some() || item.frame.pixels.len() < 65536 {
            continue;
        }
        // Admission already succeeded. If temporary headroom is tight, keep the
        // original; dropping a partially built grid releases every new lease.
        if let Some(grid) = pack(history, item, vertical, cancel) {
            item.frame.pixels = grid.tiles[0].clone();
            item.frame.archive = Some(Arc::new(grid));
        }
    }
}

pub(super) fn copy_opaque(dst: &mut [u8], src: &[u8]) {
    debug_assert_eq!(dst.len(), src.len());
    // Four pixels at a time without alignment or CPU feature requirements.
    const ALPHA: u128 = 0xff000000_ff000000_ff000000_ff000000;
    let (out, tail) = dst.as_chunks_mut::<16>();
    let (input, rest) = src.as_chunks::<16>();
    for (d, s) in out.iter_mut().zip(input) {
        *d = (u128::from_le_bytes(*s) | ALPHA).to_le_bytes();
    }
    for (d, s) in tail
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rest.as_chunks::<4>().0)
    {
        *d = [s[0], s[1], s[2], 255];
    }
}

impl Frame {
    // Copy directly across tile boundaries. Desktop captures have undefined
    // alpha, so normalize it during the copy rather than rereading the row.
    pub(super) fn copy_opaque_row(&self, y: u32, dst: &mut [u8]) {
        debug_assert_eq!(dst.len(), self.width as usize * 4);
        let mut x = 0;
        while x < self.width {
            let run = self.run(x, y);
            let start = x as usize * 4;
            copy_opaque(&mut dst[start..start + run.len()], run);
            x += (run.len() / 4) as u32;
        }
    }

    pub(super) fn run(&self, x: u32, y: u32) -> &[u8] {
        if let Some(grid) = &self.archive {
            return grid.run(x, y);
        }
        &self.pixels[((y * self.width + x) * 4) as usize..((y + 1) * self.width * 4) as usize]
    }
    pub(super) fn span(&self, lo: u32, hi: u32, y: u32) -> Cow<'_, [u8]> {
        let len = ((hi - lo) * 4) as usize;
        let first = self.run(lo, y);
        if first.len() >= len {
            return Cow::Borrowed(&first[..len]);
        }
        // At most one scanline per reader, never a decoded history cache.
        let mut row = Vec::with_capacity(len);
        row.extend_from_slice(first);
        while row.len() < len {
            let run = self.run(lo + (row.len() / 4) as u32, y);
            row.extend_from_slice(&run[..run.len().min(len - row.len())]);
        }
        Cow::Owned(row)
    }
    pub(super) fn contiguous(&self, cancel: &AtomicBool) -> Result<Frame, Error> {
        if self.archive.is_none() {
            return Ok(self.clone());
        }
        let len = (self.width * self.height * 4) as usize;
        let mut lease = crate::pixels::reserve(len).ok_or(Error::Budget)?;
        let mut data = Vec::new();
        data.try_reserve_exact(len).map_err(|_| Error::Budget)?;
        if !lease.grow_to(data.capacity()) {
            return Err(Error::Budget);
        }
        for y in 0..self.height {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            data.extend_from_slice(&self.span(0, self.width, y));
        }
        Frame::new(self.width, self.height, Pixels::from_reserved(data, lease))
    }
}
