//! Separate local animation from camera motion. The changing rectangle is
//! never positive alignment evidence: the surrounding page must prove the step.
use super::{panoramic::stationary, sticky::StickyMask, AtomicBool, Axis, Error, Frame};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub x: i64,
    pub y: i64,
    pub end_x: i64,
    pub end_y: i64,
}

impl Rect {
    pub fn translated(self, x: i64, y: i64) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            end_x: self.end_x + x,
            end_y: self.end_y + y,
        }
    }
    pub fn union(self, other: Self) -> Self {
        Self {
            x: self.x.min(other.x),
            y: self.y.min(other.y),
            end_x: self.end_x.max(other.end_x),
            end_y: self.end_y.max(other.end_y),
        }
    }
    pub fn overlap(self, other: Self) -> i64 {
        (self.end_x.min(other.end_x) - self.x.max(other.x)).max(0)
            * (self.end_y.min(other.end_y) - self.y.max(other.y)).max(0)
    }
    pub fn size(self) -> i64 {
        (self.end_x - self.x) * (self.end_y - self.y)
    }
}

// Use exact textured witnesses across independent cells. In particular a
// static column to one side of scrolling text is not a stationary surround.
#[derive(Default, Clone, Copy)]
struct Cell {
    hits: u16,
    changed: u16,
    noisy: u16,
}

pub(super) struct Evidence {
    pub area: Rect,
    pub one_sided: Option<Axis>,
    pub between_rails: bool,
    // Distinct lanes across the motion axis, not the number of textured
    // pixels. Three dense comments in one narrow column are still one lane.
    pub lanes: u32,
    pub cells: u32,
}

pub(super) fn region(
    a: &Frame,
    b: &Frame,
    (dx, dy): (i64, i64),
    mask: Option<&StickyMask>,
    physical: bool,
    known: Option<Rect>,
    cancel: &AtomicBool,
) -> Result<Option<Evidence>, Error> {
    let (w, h) = a.dimensions();
    let (ow, oh) = (i64::from(w) - dx.abs(), i64::from(h) - dy.abs());
    if ow < 48 || oh < 48 {
        return Ok(None);
    }
    let still = dx == 0 && dy == 0;
    let (a, b) = (a.bytes(), b.bytes());
    let stride = w as usize * 4;
    let mut grid = [Cell::default(); 16 * 16];
    let (nx, ny) = ((ow - 3).min(80) as u32, (oh - 3).min(80) as u32);
    let mut changes = 0;
    let mut independent = 0;
    let (mut l, mut t, mut r, mut d) = (16, 16, 0, 0);
    for j in 0..ny {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        for i in 0..nx {
            let x =
                dx.max(0) as u32 + (i * (ow as u32 - 3) + (j * 37 + i * 13) % (ow as u32 - 3)) / nx;
            let y =
                dy.max(0) as u32 + (j * (oh as u32 - 3) + (i * 43 + j * 17) % (oh as u32 - 3)) / ny;
            let (u, v) = ((i64::from(x) - dx) as u32, (i64::from(y) - dy) as u32);
            if mask.is_some_and(|m| {
                m.is_excluded_for_alignment(x, y, w, h) || m.is_excluded_for_alignment(u, v, w, h)
            }) {
                continue;
            }
            let (p, q) = (((y * w + x) * 4) as usize, ((v * w + u) * 4) as usize);
            if !physical && !still && (stationary(a, b, p, stride) || stationary(a, b, q, stride)) {
                continue;
            }
            let (col, row) = ((i * 16 / nx) as usize, (j * 16 / ny) as usize);
            let cell = &mut grid[row * 16 + col];
            let mut diff = 0;
            let mut grad = 0;
            for k in [0, 12, stride * 3] {
                for c in 0..3 {
                    diff = diff.max(a[p + k + c].abs_diff(b[q + k + c]));
                    grad = grad.max(a[p + c].abs_diff(a[p + k + c]));
                }
            }
            if diff > 12 {
                cell.changed += 1;
                changes += 1;
                if cell.changed == if still { 1 } else { 2 } {
                    l = l.min(col);
                    t = t.min(row);
                    r = r.max(col + 1);
                    d = d.max(row + 1);
                    // Once too large, even perfect remaining samples cannot rescue this offset.
                    if (r - l) * (d - t) > 176 {
                        return Ok(None);
                    }
                }
                // A patch straddling a fixed badge can disagree at both
                // ends, even though each changed pixel is fixed at one end.
                let changed = |p: usize| (0..3).any(|c| a[p + c].abs_diff(b[p + c]) > 5);
                if (0..3).any(|c| a[p + c].abs_diff(b[q + c]) > 12) && changed(p) && changed(q) {
                    independent += 1;
                }
            } else if grad >= 12 {
                if diff <= 2 {
                    // A scrolling ticker can itself align perfectly at a second
                    // offset. Its known footprint cannot vouch for the page.
                    if known.is_some_and(|k| {
                        (k.x..k.end_x).contains(&i64::from(x))
                            && (k.y..k.end_y).contains(&i64::from(y))
                    }) {
                        continue;
                    }
                    cell.hits += 1;
                } else {
                    cell.noisy += 1;
                }
            }
        }
    }
    if changes < 6 || (!physical && independent < 3) {
        return Ok(None);
    }
    if r <= l || d <= t {
        return Ok(None);
    }
    // Two independently scrolling columns are not an in-page animation.
    // Let the dedicated docking verifier decide which is the body.
    if (dy != 0 && d - t >= 15) || (dx != 0 && r - l >= 15) {
        return Ok(None);
    }
    let mut sides = [0; 4];
    let mut interior = [(0u16, 0u16); 2];
    let (mut hits, mut cells, mut cols, mut rows, mut noise) = (0, 0, 0u16, 0u16, 0);
    for (i, c) in grid.iter().enumerate() {
        let (x, y) = (i % 16, i / 16);
        let (across, along) = ((l..r).contains(&x), (t..d).contains(&y));
        if across && along {
            continue;
        }
        noise += u32::from(c.changed + c.noisy);
        if c.hits == 0 {
            continue;
        }
        cells += 1;
        hits += u32::from(c.hits);
        cols |= 1 << x;
        rows |= 1 << y;
        if across {
            sides[usize::from(y >= d)] += 1;
            if (3..13).contains(&y) {
                interior[0].0 |= 1 << y;
                interior[0].1 |= 1 << x;
            }
        }
        if along {
            sides[2 + usize::from(x >= r)] += 1;
            if (3..13).contains(&x) {
                interior[1].0 |= 1 << x;
                interior[1].1 |= 1 << y;
            }
        }
    }
    if hits < 16 || cells < 6 || rows.count_ones() < 2 || cols.count_ones() < 2 || noise * 5 > hits
    {
        return Ok(None);
    }
    let mut one_sided = None;
    let flanked = |i: usize| sides[i] >= 2 && sides[i + 1] >= 2;
    if still && !flanked(0) && !flanked(2) {
        // A clipped carousel has no witness beyond the crop. Require
        // multiple interior baselines in its own lanes on the visible side.
        // Never count just an edge bar or a full-height fixed sidebar.
        let supported = interior.map(|(lines, lanes)| {
            lines & 0x0ff0 != 0 && lines.count_ones() >= 2 && lanes.count_ones() >= 2
        });
        if d - t >= 12 || r - l >= 12 || !supported.contains(&true) {
            return Ok(None);
        }
        one_sided = match supported {
            [true, false] => Some(Axis::Vertical),
            [false, true] => Some(Axis::Horizontal),
            _ => None,
        };
    } else if still {
        // After a lateral pan, fixed rails can flank the entire scrolling
        // article. They witness a pause across it, not along it. Let the
        // requested axis go through normal translation and ticker checks.
        if d - t >= 12 && !flanked(0) {
            one_sided = Some(Axis::Horizontal);
        } else if r - l >= 12 && !flanked(2) {
            one_sided = Some(Axis::Vertical);
        }
    }
    let supported =
        |lo: usize, hi: usize| sides[lo] + sides[hi] >= 3 || (sides[lo] > 0 && sides[hi] > 0);
    if (dy != 0 && !supported(0, 1)) || (dx != 0 && !supported(2, 3)) {
        return Ok(None);
    }
    // Pad to include sparse glyph edges. Allow the inferred box to extend
    // beyond a clipped overlap so the next full exposure beats a partial one.
    let axis = |lo: usize, hi: usize, span: i64, delta: i64, extent: u32| {
        let pad = (span / 24).max(5);
        let origin = delta.max(0);
        let left = origin + lo as i64 * span / 16 - pad;
        let right = origin + (hi as i64 * span + 15) / 16 + pad;
        (
            left.max(delta.min(0)),
            right.min(i64::from(extent) + delta.max(0)),
        )
    };
    let (x, end_x) = axis(l, r, ow, dx, w);
    let (y, end_y) = axis(t, d, oh, dy, h);
    Ok(Some(Evidence {
        area: Rect { x, y, end_x, end_y },
        one_sided,
        between_rails: one_sided.is_some() && (flanked(0) || flanked(2)),
        lanes: if dy != 0 { cols } else { rows }.count_ones(),
        cells,
    }))
}
