//! Sparse browser toolbars can have only two one-pixel borders on otherwise
//! blank paper. Their interior is one occluder, not a group of independent FABs.
use super::{check, AtomicBool, Error, Frame, StickyBands, StickyMask};
use crate::long_capture::SpatialFrame;
use std::ops::Range;

// A small crop movement can leave a fragment of the old toolbar in the
// new, otherwise unmasked view. It is not a second observation of the page.
// Keep this out of registration: the new viewport must learn its own edges.
#[derive(Default)]
pub(crate) struct PanChrome {
    copies: Vec<Option<Overlap>>,
}

struct Overlap {
    anchor: usize,
    xs: Range<i64>,
    ys: Range<i64>,
}

impl PanChrome {
    pub(crate) fn new(frames: &[SpatialFrame], mask: &StickyMask) -> Self {
        let mut result = Self::default();
        let mut anchor = None;
        for i in 1..frames.len() {
            let prev = mask.geometry(i - 1);
            if std::ptr::eq(prev, mask.geometry(i)) {
                anchor = None;
                continue;
            }
            if prev.chrome.top != 0 {
                anchor = Some(i - 1);
            }
            let Some(j) = anchor else { continue };
            let (old, new) = (&frames[j], &frames[i]);
            let xs = old.x.max(new.x)
                ..(old.x + i64::from(old.frame.width)).min(new.x + i64::from(new.frame.width));
            let ys = old.y.max(new.y)
                ..(old.y + i64::from(mask.geometry(j).chrome.top))
                    .min(new.y + i64::from(new.frame.height));
            if !xs.is_empty() && !ys.is_empty() {
                result.copies.resize_with(frames.len(), || None);
                result.copies[i] = Some(Overlap { anchor: j, xs, ys });
            }
        }
        result
    }

    // Suppress only a matching world-space overlap. The earlier view is
    // still available for last-resort backfill, even with no exposed body.
    pub(crate) fn row(&self, frames: &[SpatialFrame], i: usize, y: i64) -> Option<Range<i64>> {
        let Overlap { anchor, xs, ys } = self.copies.get(i)?.as_ref()?;
        if !ys.contains(&y) {
            return None;
        }
        let read = |index: usize| {
            let f = &frames[index];
            f.frame.span(
                (xs.start - f.x) as u32,
                (xs.end - f.x) as u32,
                (y - f.y) as u32,
            )
        };
        let (a, b) = (read(*anchor), read(i));
        (a == b
            || a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .all(|(p, q)| !differs(p, q, 5)))
        .then(|| xs.clone())
    }
}

fn differs(a: &[u8], b: &[u8], threshold: u8) -> bool {
    a[0].abs_diff(b[0]) > threshold
        || a[1].abs_diff(b[1]) > threshold
        || a[2].abs_diff(b[2]) > threshold
}

fn depth(a: &Frame, b: &Frame, dy: u32, bottom: bool, cancel: &AtomicBool) -> Result<u32, Error> {
    let (w, h) = a.dimensions();
    let count = w.min(128);
    let row = |n| if bottom { h - 1 - n } else { n };
    let (first, second) = if bottom {
        (b.bytes(), a.bytes())
    } else {
        (a.bytes(), b.bytes())
    };
    let (mut support, mut contrast, mut end, mut scanned) = (0u16, 0, 0, 0);
    let mut transitions = 0;
    // Stop at the first moving line, even when there's another stationary
    // object below. A single corner badge cannot establish a full-width band.
    for n in 0..(h / 4).min(h - dy) {
        check(cancel)?;
        let mut changed = 0;
        let mut ink = 0u16;
        for k in 0..count {
            let x = (2 * k + 1) * w / (2 * count);
            let pos = |v| ((row(v) * w + x) * 4) as usize;
            let p = &second[pos(n)..];
            if differs(&first[pos(n)..], p, 8) {
                changed += 1;
                if changed * 48 > count {
                    break;
                }
            } else if n > 0 && differs(p, &second[pos(n - 1)..], 18) {
                ink |= 1 << (k * 12 / count);
                if differs(p, &first[pos(n + dy)..], 14) {
                    contrast += 1;
                }
            }
        }
        if changed * 48 > count {
            // A search field may repaint *inside* its stationary outline on
            // docking. A later common horizontal border disproves this cut.
            if end != 0
                && !bottom
                && (n + 1..(n + h / 12).min(h / 4)).any(|v| {
                    let mut common = 0;
                    for k in 0..count {
                        let x = (2 * k + 1) * w / (2 * count);
                        let i = ((v * w + x) * 4) as usize;
                        let j = i - w as usize * 4;
                        if differs(&second[i..], &second[j..], 18)
                            && !differs(&first[i..], &second[i..], 5)
                            && !differs(&first[j..], &second[j..], 5)
                        {
                            common += 1;
                        }
                    }
                    common * 3 > count
                })
            {
                return Ok(0);
            }
            // An opaque scrollbar flush against the crop may have no inner
            // detail at all. Require a strong boundary in *both* exposures,
            // not just moving text entering an otherwise blank margin.
            if end == 0 && n >= 3 {
                let mut boundary = 0;
                for k in 0..count {
                    let x = (2 * k + 1) * w / (2 * count);
                    let pos = |v| ((row(v) * w + x) * 4) as usize;
                    let p = &second[pos(n - 1)..];
                    if !differs(p, &first[pos(n - 1)..], 8)
                        && differs(p, &first[pos(n)..], 18)
                        && differs(p, &second[pos(n)..], 18)
                        && differs(p, &first[pos(n - 1 + dy)..], 14)
                    {
                        boundary += 1;
                    }
                }
                if boundary * 4 >= count * 3 {
                    return Ok(n);
                }
            }
            break;
        }
        scanned = n + 1;
        if ink != 0 {
            end = scanned;
            support |= ink;
            transitions += 1;
        }
    }
    // The first scroll can repaint the inside of a search box immediately
    // after its top outline. A lone transition must not cap every later pair.
    if support.count_ones() < 6 || contrast < 6 || end < 3 || transitions < 2 {
        return Ok(0);
    }
    // Bound blank padding and the shadow by the last actual feature. A blank
    // paragraph below a search box must not grow the bar on later frames.
    Ok(scanned.min(end + (h / 48).clamp(6, 32)))
}

fn update_depth(current: u32, candidate: u32) -> u32 {
    match (current, candidate) {
        (0, n) | (n, 0) => n,
        (a, b) => a.min(b),
    }
}

pub(crate) fn detect(
    a: &Frame,
    b: &Frame,
    dy: i64,
    cancel: &AtomicBool,
) -> Result<StickyBands, Error> {
    if dy == 0 || dy.unsigned_abs() >= u64::from(a.height) || a.width < 64 || a.height < 64 {
        return Ok(StickyBands::default());
    }
    let (a, b) = if dy > 0 { (a, b) } else { (b, a) };
    let delta = dy.unsigned_abs() as u32;
    Ok(StickyBands {
        top: depth(a, b, delta, false, cancel)?,
        bottom: depth(a, b, delta, true, cancel)?,
        ..Default::default()
    })
}

impl StickyBands {
    pub(crate) fn combine_chrome(&mut self, next: Self) {
        self.top = update_depth(self.top, next.top);
        self.bottom = update_depth(self.bottom, next.bottom);
    }

    pub(crate) fn include_chrome(&mut self, pair: Self) {
        if pair.top != 0 {
            self.top = pair.top;
        }
        if pair.bottom != 0 {
            self.bottom = pair.bottom;
        }
    }
}

impl super::StickyMask {
    // Drop shadows darken moving pixels *past* the stationary boundary. Never
    // trim these rows off the genuine first/last frame or off the docked list.
    pub(crate) fn body_rows(&self, h: u32, first: bool, last: bool) -> std::ops::Range<u32> {
        let inset = |size: u32, sparse: u32, keep: bool| {
            if keep {
                0
            } else if sparse != 0 {
                size + (h / 72).clamp(4, 20)
            } else {
                size
            }
        };
        inset(self.bands.top, self.chrome.top, first)
            ..h.saturating_sub(inset(self.bands.bottom, self.chrome.bottom, last))
    }
}
