//! Keep a single observed instant per animated page region. Only indices and
//! world bounds survive admission; archived pixels stay in their original tiles.
use super::{
    carousel::{self, Rect},
    sticky::{
        chrome::PanChrome,
        sidebar::{Layout, Sidebar},
        StickyBands, StickyMask,
    },
    AtomicBool, Error, Frame, SpatialFrame,
};
use std::sync::atomic::Ordering;

pub(super) fn observe(
    a: &Frame,
    b: &Frame,
    motion: (i64, i64),
    edges: StickyBands,
    side: Option<Sidebar>,
    physical: bool,
    cancel: &AtomicBool,
) -> Result<Option<Rect>, Error> {
    let mut mask = StickyMask::empty();
    mask.bands = edges;
    if let Some(s) = side {
        if s.column.lo == 0 {
            mask.bands.left = s.column.hi;
        } else {
            mask.bands.right = a.width - s.column.lo;
        }
    }
    let Some(evidence) = carousel::region(a, b, motion, Some(&mask), physical, None, cancel)?
    else {
        return Ok(None);
    };
    Ok(Some(expand(
        a,
        b,
        motion,
        mask.bands,
        evidence.area,
        cancel,
    )?))
}

// Faint card backgrounds can extend far beyond the moving text. Once the
// motion is proven, follow low-contrast changes on the same rows/columns.
fn expand(
    a: &Frame,
    b: &Frame,
    (dx, dy): (i64, i64),
    bands: StickyBands,
    area: Rect,
    cancel: &AtomicBool,
) -> Result<Rect, Error> {
    let (w, h) = a.dimensions();
    let (sx, sy) = (w.div_ceil(384).max(1), h.div_ceil(384).max(1));
    let mut result = area;
    let left = i64::from(bands.left) + dx.max(0);
    let right = i64::from(w.saturating_sub(bands.right)) + dx.min(0);
    let top = i64::from(bands.top) + dy.max(0);
    let bottom = i64::from(h.saturating_sub(bands.bottom)) + dy.min(0);
    for y in (top..bottom).step_by(sy as usize) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let in_row = (area.y..area.end_y).contains(&y);
        for x in (left..right).step_by(sx as usize) {
            if !in_row && !(area.x..area.end_x).contains(&x) {
                continue;
            }
            let p = a.run(x as u32, y as u32);
            let q = b.run((x - dx) as u32, (y - dy) as u32);
            if (0..3).any(|c| p[c].abs_diff(q[c]) >= 5) {
                result = result.union(Rect {
                    x: (x - i64::from(sx)).max(left),
                    y: (y - i64::from(sy)).max(top),
                    end_x: (x + 1 + i64::from(sx)).min(right),
                    end_y: (y + 1 + i64::from(sy)).min(bottom),
                });
            }
        }
    }
    // A change running into the old crop edge is censored, not complete.
    // Include a pixel on the newly exposed side to break a coverage tie:
    // otherwise sharpness can paste half the old slide over the new one.
    if dy > 0 && result.end_y >= bottom - i64::from(sy) {
        result.end_y = result.end_y.max(bottom + 1);
    } else if dy < 0 && result.y <= top + i64::from(sy) {
        result.y = result.y.min(top - 1);
    }
    if dx > 0 && result.end_x >= right - i64::from(sx) {
        result.end_x = result.end_x.max(right + 1);
    } else if dx < 0 && result.x <= left + i64::from(sx) {
        result.x = result.x.min(left - 1);
    }
    Ok(result)
}

struct Sample {
    area: Rect,
    // A clipped change might continue through the newly exposed strip.
    // This wider guard is for registration only, never for repainting.
    guard: Rect,
    source: usize,
}

#[derive(Default)]
pub(super) struct Snapshots {
    samples: Vec<Sample>,
    pub(super) refinements: u64,
}

// Compare local edge strength, not brightness. A faded/blurred transition
// should lose to a sharp frame; minor changes must not make the preview flicker.
fn sharpness(f: &Frame, area: Rect) -> u64 {
    let mut score = 0;
    for y in (area.y..area.end_y - 1).step_by(((area.end_y - area.y) / 80).max(1) as usize) {
        for x in (area.x..area.end_x - 1).step_by(((area.end_x - area.x) / 80).max(1) as usize) {
            let (x, y) = (x as u32, y as u32);
            let p = f.run(x, y);
            for q in [f.run(x + 1, y), f.run(x, y + 1)] {
                let contrast = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap();
                score += u64::from(contrast).pow(2);
            }
        }
    }
    score
}

fn visible(item: &SpatialFrame, mask: &StickyMask, i: usize, area: Rect) -> Rect {
    let (w, h) = item.frame.dimensions();
    let view = mask.geometry(i);
    let rows = view.body_rows(h, false, false);
    let mut left = view.bands.left;
    let mut right = w.saturating_sub(view.bands.right);
    if let Some(Some(side)) = mask.sidebars.get(i) {
        if side.column.lo == 0 {
            left = left.max(side.column.hi);
        } else {
            right = right.min(side.column.lo);
        }
    }
    Rect {
        x: area.x.max(item.x + i64::from(left)),
        end_x: area.end_x.min(item.x + i64::from(right)),
        y: area.y.max(item.y + i64::from(rows.start)),
        end_y: area.end_y.min(item.y + i64::from(rows.end)),
    }
}

impl Snapshots {
    fn current(&self, (x, y): (i64, i64), frame: &Frame) -> Option<&Sample> {
        let view = Rect {
            x,
            y,
            end_x: x + i64::from(frame.width),
            end_y: y + i64::from(frame.height),
        };
        self.samples
            .iter()
            .max_by_key(|s| s.area.overlap(view))
            .filter(|s| s.area.overlap(view) > 0)
    }
    pub fn active(&self, (x, y): (i64, i64), frame: &Frame) -> Option<Rect> {
        self.current((x, y), frame)
            .map(|s| s.guard.translated(-x, -y))
    }
    pub fn measured(&self, (x, y): (i64, i64), frame: &Frame) -> Option<Rect> {
        self.current((x, y), frame)
            .map(|s| s.area.translated(-x, -y))
    }
    pub fn retains(&self, i: usize) -> bool {
        self.samples.iter().any(|s| s.source == i)
    }
    pub fn removed(&mut self, i: usize) {
        for sample in &mut self.samples {
            if sample.source > i {
                sample.source -= 1;
            }
        }
    }
    pub fn still(
        &mut self,
        frames: &mut [SpatialFrame],
        frame: Frame,
        bands: StickyBands,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let has_overlap = frames.len() > 1;
        let last = frames.last_mut().unwrap();
        let old = &last.frame;
        let Some(evidence) = carousel::region(old, &frame, (0, 0), None, false, None, cancel)?
        else {
            return Ok(());
        };
        let area = expand(
            old,
            &frame,
            (0, 0),
            StickyBands::default(),
            evidence.area,
            cancel,
        )?;
        // Once adjacent tiles exist, a repaint cut off by the crop or a
        // toolbar could replace only half a slide in their shared rows.
        if has_overlap
            && (area.y <= i64::from(bands.top)
                || area.end_y >= i64::from(old.height.saturating_sub(bands.bottom))
                || area.x <= i64::from(bands.left)
                || area.end_x >= i64::from(old.width.saturating_sub(bands.right)))
        {
            return Ok(());
        }
        if sharpness(&frame, area) * 4 <= sharpness(old, area) * 5 {
            return Ok(());
        }
        // Swapping a same-position reference is safe only when every byte
        // outside the detected animation is unchanged, including the dock.
        let stride = old.width as usize * 4;
        for (y, (a, b)) in old
            .bytes()
            .chunks_exact(stride)
            .zip(frame.bytes().chunks_exact(stride))
            .enumerate()
        {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let (lo, hi) = if (area.y..area.end_y).contains(&(y as i64)) {
                (area.x as usize * 4, area.end_x as usize * 4)
            } else {
                (0, 0)
            };
            if a[..lo] != b[..lo] || a[hi..] != b[hi..] {
                return Ok(());
            }
        }
        last.frame = frame;
        self.refinements = self.refinements.wrapping_add(1);
        Ok(())
    }
    pub fn record(&mut self, frames: &[SpatialFrame], rect: Rect, mask: &StickyMask) {
        let last = frames.len() - 1;
        let a = &frames[last - 1];
        let area = rect.translated(a.x, a.y);
        // Padded glyph bounds of adjacent slides can touch. Don't chain
        // them into a region which no single viewport could ever cover.
        let sample = if let Some(s) = self.samples.iter_mut().find(|s| {
            let joined = s.area.union(area);
            s.area.overlap(area) * 3 >= s.area.size().min(area.size())
                && joined.end_x - joined.x <= i64::from(a.frame.width)
                && joined.end_y - joined.y <= i64::from(a.frame.height)
        }) {
            s.area = s.area.union(area);
            s
        } else {
            self.samples.push(Sample {
                area,
                guard: area,
                source: last - 1,
            });
            self.samples.last_mut().unwrap()
        };
        let b = &frames[last];
        sample.guard = sample.area;
        if rect.end_y > i64::from(a.frame.height) {
            sample.guard.end_y = sample.guard.end_y.max(b.y + i64::from(b.frame.height));
        } else if rect.y < 0 {
            sample.guard.y = sample.guard.y.min(b.y);
        }
        if rect.end_x > i64::from(a.frame.width) {
            sample.guard.end_x = sample.guard.end_x.max(b.x + i64::from(b.frame.width));
        } else if rect.x < 0 {
            sample.guard.x = sample.guard.x.min(b.x);
        }
        let quality = |i: usize| {
            let f = &frames[i];
            let part = visible(f, mask, i, sample.area);
            let size = (part.end_x - part.x).max(0) * (part.end_y - part.y).max(0);
            (size, sharpness(&f.frame, part.translated(-f.x, -f.y)))
        };
        let mut best = quality(sample.source);
        for index in [last - 1, last] {
            if index == sample.source {
                continue;
            }
            let q = quality(index);
            if q.0 > best.0 || (q.0 == best.0 && q.1 * 4 > best.1 * 5) {
                sample.source = index;
                best = q;
            }
        }
    }

    // Both the thumbnail and an arbitrary export band use the same selected
    // source. Never paint over a masked control, toolbar or docked list.
    pub fn paint(
        &self,
        frames: &[SpatialFrame],
        (mask, layout, chrome): (&StickyMask, &Layout<'_>, &PanChrome),
        (left, top, w, h): (i64, i64, u32, u32),
        (mw, mh): (u32, u32),
        pixels: &mut [u8],
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let center =
            |i: u32, n: u32, m: u32| (i64::from(i * 2 + 1) * i64::from(n)) / (2 * i64::from(m));
        for sample in &self.samples {
            let i = sample.source;
            let item = &frames[i];
            let area = visible(item, mask, i, sample.area).translated(-left, -top);
            if area.end_x <= area.x.max(0)
                || area.end_y <= area.y.max(0)
                || area.x >= i64::from(w)
                || area.y >= i64::from(h)
            {
                continue;
            }
            let bounds = |lo: i64, hi: i64, n: u32, m: u32| {
                let scale = |x: i64| x.clamp(0, i64::from(n)) * i64::from(m);
                (scale(lo) / i64::from(n)) as u32
                    ..((scale(hi) + i64::from(n) - 1) / i64::from(n)) as u32
            };
            let xs = bounds(area.x, area.end_x, w, mw);
            let view = mask.geometry(i);
            let floating = mask.floating.get(i).and_then(Option::as_deref);
            let rail = mask.rails.get(i).copied().flatten();
            // A white (or dark) card background often also occurs at the
            // same screen coordinates in other frames. It is not an icon.
            let paper = if floating.is_some() || view.has_fab() {
                background(&item.frame, sample.area.translated(-item.x, -item.y))
            } else {
                None
            };
            for y in bounds(area.y, area.end_y, h, mh) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let sy = center(y, h, mh);
                if !(area.y..area.end_y).contains(&sy) {
                    continue;
                }
                let v = (sy + top - item.y) as u32;
                // A pan may expose the tail of an earlier dock even though
                // the new viewport itself has no fixed sidebar or toolbar.
                let protected = layout.row(i, sy + top).map(|(column, _)| column);
                let toolbar = chrome.row(frames, i, sy + top);
                for x in xs.clone() {
                    let sx = center(x, w, mw);
                    if !(area.x..area.end_x).contains(&sx) {
                        continue;
                    }
                    let u = (sx + left - item.x) as u32;
                    if protected.is_some_and(|c| c.contains(u))
                        || toolbar.as_ref().is_some_and(|r| r.contains(&(sx + left)))
                        || rail.is_some_and(|r| r.background(u, v).is_some())
                    {
                        continue;
                    }
                    let src = &item.frame.run(u, v)[..3];
                    if (view.is_fab_pixel(u, v) || floating.is_some_and(|m| m.at(u, v).is_some()))
                        && !paper.is_some_and(|bg| (0..3).all(|c| src[c].abs_diff(bg[c]) <= 18))
                    {
                        continue;
                    }
                    let p = ((y * mw + x) * 4) as usize;
                    if pixels[p + 3] != 0 {
                        pixels[p..p + 3].copy_from_slice(src);
                    }
                }
            }
        }
        Ok(())
    }
}

// Majority vote with a second pass: a video without a dominant paper color
// must continue to obey the floating-control mask.
fn background(f: &Frame, area: Rect) -> Option<[u8; 3]> {
    let mut candidate = [0u8; 3];
    let mut votes = 0;
    let mut samples = 0;
    let points = || {
        (0..256).filter_map(|i| {
            let x = area.x + (i % 16 * 2 + 1) * (area.end_x - area.x) / 32;
            let y = area.y + (i / 16 * 2 + 1) * (area.end_y - area.y) / 32;
            if !(0..i64::from(f.width)).contains(&x) || !(0..i64::from(f.height)).contains(&y) {
                return None;
            }
            Some(&f.run(x as u32, y as u32)[..3])
        })
    };
    let similar = |p: &[u8], bg: [u8; 3]| (0..3).all(|c| p[c].abs_diff(bg[c]) <= 12);
    for p in points() {
        if votes == 0 {
            candidate.copy_from_slice(p);
        }
        votes += if similar(p, candidate) { 1 } else { -1 };
        samples += 1;
    }
    (points().filter(|p| similar(p, candidate)).count() * 2 > samples).then_some(candidate)
}
