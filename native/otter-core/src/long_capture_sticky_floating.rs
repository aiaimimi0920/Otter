//! Screen-fixed islands inside a scrolling page. Large panels can be backfilled
//! on the first registered pair. Small badges and flat fills need three frames.
use super::{check, Error, StickyConfig, BLOCK_SIZE as TILE};
use crate::long_capture::SpatialFrame;
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mask {
    columns: u32,
    // One byte per tile, bounded by the session's total input pixels. Zero
    // means ordinary content; a nonzero index refers to a compact island.
    cells: Vec<u8>,
    fills: Vec<Option<[u8; 3]>>,
    fixed_pixels: Vec<u64>,
    samples: usize,
}

fn rgb(frame: &SpatialFrame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * frame.frame.width + x) * 4) as usize;
    frame.frame.bytes()[i..i + 3].try_into().unwrap()
}

fn diff(a: [u8; 3], b: [u8; 3]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

fn fixed(frames: &[SpatialFrame], x: u32, y: u32) -> bool {
    let c = rgb(&frames[1], x, y);
    diff(c, rgb(&frames[0], x, y)) <= 5
        && (frames.len() == 2 || diff(c, rgb(&frames[2], x, y)) <= 5)
}

impl Mask {
    // Visit only obstructed pixels, not the entire screenshot, when proving
    // that dropping a sample leaves a real source for every exposed strip.
    pub(crate) fn obstructs(&self, mut needed: impl FnMut(u32, u32) -> bool) -> bool {
        for (i, &bits) in self.fixed_pixels.iter().enumerate() {
            if bits == 0 {
                continue;
            }
            let mut remaining = bits;
            while remaining != 0 {
                let bit = remaining.trailing_zeros();
                remaining &= remaining - 1;
                let x = i as u32 % self.columns * TILE + bit % TILE;
                let y = i as u32 / self.columns * TILE + bit / TILE;
                if needed(x, y) {
                    return true;
                }
            }
        }
        false
    }
    pub(crate) fn provisional(&self) -> bool {
        self.samples == 2
    }
    // Check the actual pixel inside a candidate tile, so the halo never removes
    // adjacent moving text. None means visible; Some(None) requires real backfill.
    pub(crate) fn at(&self, x: u32, y: u32) -> Option<Option<[u8; 3]>> {
        let i = ((y / TILE) * self.columns + x / TILE) as usize;
        let id = *self.cells.get(i)?;
        if id == 0 || self.fixed_pixels[i] & (1 << ((y % TILE) * TILE + x % TILE)) == 0 {
            return None;
        }
        Some(self.fills[id as usize - 1])
    }
}

// Compare the same screen location with the same document location in
// each neighbor. Never count a missing overlap as proof of an obstruction.
fn world_diff(a: &SpatialFrame, b: &SpatialFrame, x: u32, y: u32) -> Option<u8> {
    let (u, v) = (x as i64 + a.x - b.x, y as i64 + a.y - b.y);
    if !(0..i64::from(b.frame.width)).contains(&u) || !(0..i64::from(b.frame.height)).contains(&v) {
        return None;
    }
    Some(diff(rgb(a, x, y), rgb(b, u as u32, v as u32)))
}

fn evidence(frames: &[SpatialFrame], x: u32, y: u32) -> bool {
    fixed(frames, x, y)
        && (0..frames.len()).step_by(2).all(|i| {
            let (a, b) = (&frames[1], &frames[i]);
            world_diff(a, b, x, y).is_some_and(|v| v >= 16)
                || world_diff(b, a, x, y).is_some_and(|v| v >= 16)
        })
}

// A short scroll only exposes the leading and trailing edges of a solid
// button. Join those witnesses along the motion axis through stationary
// tiles, never through moving text. The usual size/ring checks still apply.
fn bridge_edges(frames: &[SpatialFrame], hits: &mut [u8], cols: u32, rows: u32) {
    let (lines, length, stride, pitch) = if frames.iter().all(|f| f.x == frames[0].x) {
        (cols, rows, cols, 1)
    } else if frames.iter().all(|f| f.y == frames[0].y) {
        (rows, cols, 1, cols)
    } else {
        return;
    };
    let (w, h) = frames[0].frame.dimensions();
    for line in 0..lines {
        let index = |i| (line * pitch + i * stride) as usize;
        let mut prev = None;
        for i in 0..length {
            if hits[index(i)] < 2 {
                continue;
            }
            if let Some(start) = prev.replace(i) {
                let gap = start + 1..i;
                if gap.clone().all(|k| {
                    let p = index(k) as u32;
                    let x = (p % cols * TILE + TILE / 2).min(w - 1);
                    let y = (p / cols * TILE + TILE / 2).min(h - 1);
                    fixed(frames, x, y) && fixed(frames, x.saturating_sub(2), y.saturating_sub(2))
                }) {
                    for k in gap {
                        hits[index(k)] = 2;
                    }
                }
            }
        }
    }
}

// Require a registered surround on each available transition. A solid fallback
// is only possible if every sampled pixel on the outer ring agrees across frames.
fn surround(frames: &[SpatialFrame], [l, t, r, b]: [u32; 4]) -> Option<Option<[u8; 3]>> {
    let color = rgb(&frames[1], l, t);
    let mut flat = true;
    let mut votes = [(0, 0); 2];
    let (w, h) = frames[0].frame.dimensions();
    for (x, y) in (l..=r)
        .flat_map(|x| [(x, t), (x, b)])
        .filter(|&(_, y)| y != 0 && y + 1 < h)
        .chain(
            (t..=b)
                .flat_map(|y| [(l, y), (r, y)])
                .filter(|&(x, _)| x != 0 && x + 1 < w),
        )
    {
        flat &= frames.iter().all(|f| diff(color, rgb(f, x, y)) <= 2);
        for (vote, other) in votes.iter_mut().zip(frames.iter().step_by(2)) {
            // One direction can lead *into* the panel; the other can still
            // prove the surrounding document follows the accepted offset.
            for (src, dst) in [(&frames[1], other), (other, &frames[1])] {
                let (u, v) = (x as i64 + src.x - dst.x, y as i64 + src.y - dst.y);
                if (i64::from(l) + 1..i64::from(r)).contains(&u)
                    && (i64::from(t) + 1..i64::from(b)).contains(&v)
                {
                    continue;
                }
                if let Some(d) = world_diff(src, dst, x, y) {
                    vote.0 += i32::from(d <= 8);
                    vote.1 += 1;
                }
            }
        }
    }
    votes
        .iter()
        .take(frames.len() - 1)
        .all(|&(good, n)| good >= 8 && good * 2 >= n)
        .then_some(flat.then_some(color))
}

pub(crate) fn detect(
    all: &[SpatialFrame],
    steps: usize,
    cancel: &AtomicBool,
) -> Result<Option<Arc<Mask>>, Error> {
    let start = all.len() - steps - 1;
    let frames = &all[start..];
    let (w, h) = frames[0].frame.dimensions();
    let (cols, rows) = (w.div_ceil(TILE), h.div_ceil(TILE));
    if cols < 5 || rows < 5 {
        return Ok(None);
    }
    // The first pair can only authorize a large island. Skip the dense pass
    // when a sparse grid finds no stationary pixels contradicting motion.
    if steps == 1 {
        let mut conflicts = 0;
        'probe: for y in (0..h).step_by(h.div_ceil(48) as usize) {
            check(cancel)?;
            for x in (0..w).step_by(w.div_ceil(48) as usize) {
                if evidence(frames, x, y) {
                    conflicts += 1;
                    if conflicts >= 4 {
                        break 'probe;
                    }
                }
            }
        }
        if conflicts < 4 {
            return Ok(None);
        }
    }
    let n = (cols * rows) as usize;
    let mut hits = vec![0u8; n];
    for row in 0..rows {
        check(cancel)?;
        for col in 0..cols {
            let (x0, y0) = (col * TILE, row * TILE);
            // Moving texture is the common case. Reject these tiles with a
            // few witnesses before paying for world-coordinate comparisons.
            if ![(1, 1), (6, 1), (1, 6), (6, 6), (4, 4)]
                .into_iter()
                .any(|(u, v)| fixed(frames, (x0 + u).min(w - 1), (y0 + v).min(h - 1)))
            {
                continue;
            }
            let hit = &mut hits[(row * cols + col) as usize];
            for y in (y0..(y0 + TILE).min(h)).step_by(2) {
                for x in (x0..(x0 + TILE).min(w)).step_by(2) {
                    if evidence(frames, x, y) {
                        *hit += 1;
                    }
                }
            }
        }
    }
    bridge_edges(frames, &mut hits, cols, rows);
    let mut map = Mask {
        columns: cols,
        cells: Vec::new(),
        fills: Vec::new(),
        fixed_pixels: Vec::new(),
        samples: frames.len(),
    };
    let max_area = (n as f32 * StickyConfig::default().max_fab_area_ratio).ceil() as u32;
    let mut queue = Vec::new();
    for i in 0..n {
        if hits[i] < 2 {
            continue;
        }
        check(cancel)?;
        let (x, y) = (i as u32 % cols, i as u32 / cols);
        let (mut l, mut t, mut r, mut b) = (x, y, x, y);
        let mut count = std::mem::take(&mut hits[i]) as u32;
        queue.push((x, y));
        while let Some((x, y)) = queue.pop() {
            l = l.min(x);
            t = t.min(y);
            r = r.max(x);
            b = b.max(y);
            for v in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(cols - 1) {
                    let hit = &mut hits[(v * cols + u) as usize];
                    if *hit >= 2 {
                        count += std::mem::take(hit) as u32;
                        queue.push((u, v));
                    }
                }
            }
        }
        let area = (r - l + 1) * (b - t + 1);
        let large = area > max_area;
        let touches = l == 0 || t == 0 || r + 1 >= cols || b + 1 >= rows;
        if count < 6 || (!large && (steps < 2 || touches)) || (large && count < area.max(24)) {
            continue;
        }
        let ring = [
            l.saturating_sub(1) * TILE,
            t.saturating_sub(1) * TILE,
            ((r + 2) * TILE).min(w) - 1,
            ((b + 2) * TILE).min(h) - 1,
        ];
        let Some(fill) = surround(frames, ring) else {
            continue;
        };
        if map.cells.is_empty() {
            map.cells.resize(n, 0);
        }
        // A flat ring cannot tell us what was behind a large panel. Never
        // invent document pixels: uncovered samples win, then original ink.
        map.fills.push(if large { None } else { fill });
        for row in t.saturating_sub(1)..=(b + 1).min(rows - 1) {
            let a = (row * cols + l.saturating_sub(1)) as usize;
            let end = (row * cols + (r + 2).min(cols)) as usize;
            map.cells[a..end].fill(map.fills.len() as u8);
        }
        if map.fills.len() == 64 {
            break;
        }
    }
    if map.cells.is_empty() {
        return Ok(None);
    }
    // Freeze the screen-space evidence before its witnesses can be compacted.
    // One bit per pixel; only tiles claimed by an island need comparisons.
    const { assert!(TILE * TILE == 64) };
    map.fixed_pixels.resize(n, 0);
    for (i, &id) in map.cells.iter().enumerate() {
        if id == 0 {
            continue;
        }
        check(cancel)?;
        let (x0, y0) = (i as u32 % cols * TILE, i as u32 / cols * TILE);
        for y in y0..(y0 + TILE).min(h) {
            for x in x0..(x0 + TILE).min(w) {
                if fixed(frames, x, y) {
                    map.fixed_pixels[i] |= 1 << ((y - y0) * TILE + x - x0);
                }
            }
        }
    }
    Ok(Some(Arc::new(map)))
}
