//! Resolve competing text layers before global tier normalisation.
use super::{stage2::RawElement, InpaintError, PixelRect, PlaceholderKind, MAX_PLACEHOLDERS};
use crate::translation_color_fit as color;

// A saturated, dense silhouette at the start of an OCR line can be a
// standalone symbol (e.g. a loudspeaker), not a disk or a text stroke.
pub(super) fn leading_symbol(
    c: &super::shapes::Component,
    words: &[super::OcrWordBox],
    source: &[u8],
    stride: usize,
) -> bool {
    let r = c.rect;
    let [red, green, blue] = color::read(source, stride, r.x + r.width / 4, r.y + r.height / 2);
    (18..=32).contains(&r.width)
        && red.max(green).max(blue) - red.min(green).min(blue) >= 80
        && (40..=75).contains(&(c.count * 100 / (r.width * r.height)))
        && words.iter().any(|w| {
            let b = w.rect;
            b.x.abs_diff(r.x) <= 2
                && b.y.abs_diff(r.y) <= 4
                && b.height.abs_diff(r.height) <= 5
                && b.right() >= r.right() + r.width / 2
        })
}

// A leading disk can own more than half of a one-glyph OCR box. Require
// remaining ink, not just the whitespace between two cleared icons.
pub(super) fn trim_label(r: &mut PixelRect, fg: &[bool], region: PixelRect) -> bool {
    if r.width > 96 || r.height > 96 {
        return false;
    }
    let left = r.x.max(region.x);
    let right = r.right().min(region.right());
    if right <= left {
        return false;
    }
    let (mut lo, mut hi, mut rows) = (right, left, 0);
    for y in r.y.max(region.y)..r.bottom().min(region.bottom()) {
        let start = (y - region.y) * region.width + left - region.x;
        let row = &fg[start..start + right - left];
        if let Some(x) = row.iter().position(|&v| v) {
            rows += 1;
            lo = lo.min(left + x);
            hi = hi.max(left + row.iter().rposition(|&v| v).unwrap() + 1);
        }
    }
    if rows < 4 || hi < lo + 3 {
        return false;
    }
    r.x = lo;
    r.width = hi - lo;
    true
}

// Retain the ordinary label gap for short controls, figures and table cells.
// A tightly stacked neighbouring line gives a short opening phrase context;
// repeated column starts instead indicate two independently aligned cells.
pub(super) fn continuous_copy(items: &[RawElement], a: PixelRect, b: PixelRect) -> bool {
    use PlaceholderKind::{BodyBar, TitleBar};
    let h = a.height.min(b.height);
    if a.width < 3 * h || b.width < h {
        return false;
    }
    let wide = a.width + b.width >= 12 * h && (b.width >= 3 * h || a.width >= 16 * h);
    let mut stacked = false;
    for p in items {
        let r = p.rect;
        if !matches!(p.kind, BodyBar | TitleBar)
            || r.height.abs_diff(h) > 4
            || r.y.abs_diff(a.y) > 2 * h
            || (r.bottom() > a.y && r.y < a.bottom())
        {
            continue;
        }
        if r.x.abs_diff(b.x) <= 3 && r.width >= 3 * h {
            return false;
        }
        stacked |= r.x.abs_diff(a.x) <= 4 && r.width >= 5 * h && r.y.abs_diff(a.y) <= h * 5 / 3;
    }
    wide || (stacked && a.width + b.width >= 7 * h && b.width >= 2 * h)
}

// OCR and edge runs can both miss one character between scripts. A wider
// gap is not whitespace if a full-height ink island lies between clean gutters.
pub(super) fn missing_glyph(source: &[u8], stride: usize, a: PixelRect, b: PixelRect) -> bool {
    let gap = b.x.saturating_sub(a.right());
    let (top, bottom) = (a.y.max(b.y), a.bottom().min(b.bottom()));
    let h = bottom.saturating_sub(top);
    if h < 14 || gap < h || gap > h * 2 || a.width.min(b.width) < 4 * h {
        return false;
    }
    let read = |x, y| color::read(source, stride, x, y);
    let bg = read(a.right() + 1, top);
    let ink = |x, y| color::ink_distance(read(x, y), bg) > 240;
    let cols = a.right() + 2..b.x - 2;
    let rows = top..bottom;
    rows.clone()
        .all(|y| !ink(a.right() + 1, y) && !ink(b.x - 2, y))
        && rows
            .clone()
            .filter(|&y| cols.clone().any(|x| ink(x, y)))
            .count()
            * 4
            >= h * 3
        && cols.filter(|&x| rows.clone().any(|y| ink(x, y))).count() * 2 >= h
}

// Descenders and OCR rounding can make a single line a pixel taller than
// its peers. Require matching body lines on both sides, not just a list label.
fn paragraph(items: &[RawElement], r: PixelRect) -> bool {
    let (mut above, mut below) = (false, false);
    for item in items {
        let b = item.rect;
        if item.kind != PlaceholderKind::BodyBar
            || b.x.abs_diff(r.x) > 4
            || b.width < r.height * 3
            || b.height.abs_diff(r.height) > 3
            || b.y.abs_diff(r.y) > r.height * 2
        {
            continue;
        }
        above |= b.bottom() <= r.y;
        below |= b.y >= r.bottom();
    }
    above && below
}

struct Paper<'a> {
    source: &'a [u8],
    stride: usize,
    region: PixelRect,
    rules: &'a [bool],
}

impl Paper<'_> {
    // A title can interrupt a fading line. Only clear both flanks when they
    // demonstrate the same downward fade on quiet paper, never a solid rule.
    fn flanks(&self, r: PixelRect) -> Option<[PixelRect; 2]> {
        if r.y < self.region.y + 4 || r.bottom() + 3 >= self.region.bottom() || r.width > 1536 {
            return None;
        }
        let top = r.y - 4;
        let bottom = r.bottom() + 3;
        let read = |x, y| color::read(self.source, self.stride, x, y);
        let bg = read(r.x, top);
        let delta = |x, y| color::ink_distance(bg, read(x, y)) / 7;
        let strong = |&x: &usize| (r.y..r.bottom()).any(|y| delta(x, y) > 52);
        // Include one antialias pixel in the title instead of measuring its
        // edge as a dark stem of the background text.
        let left = (r.x..r.right()).find(strong)?.saturating_sub(1);
        let right = (r.x..r.right()).rfind(strong)? + 2;
        if right - left < r.height * 3 || left <= self.region.x || right >= self.region.right() {
            return None;
        }
        let flank = |start: usize, limit: usize, reverse: bool| {
            let mut peaks = [0u16; 56];
            let (mut ink, mut gaps, mut columns) = (0, 0, 0);
            for d in 0..limit.min(384) {
                let x = if reverse { start - 1 - d } else { start + d };
                let mut occupied = false;
                for y in top..=bottom {
                    let v = delta(x, y);
                    if self.rules[(y - self.region.y) * self.region.width + x - self.region.x]
                        || v > 48
                        || (v > 2 && (y == top || y == bottom))
                    {
                        return None;
                    }
                    peaks[y - top] = peaks[y - top].max(v);
                    occupied |= v >= 3;
                }
                if occupied {
                    columns = d + 1;
                    ink += 1;
                    gaps = 0;
                } else {
                    gaps += 1;
                    if gaps > 14 {
                        break;
                    }
                }
            }
            let first = peaks.iter().position(|&v| v >= 5)?;
            let last = peaks.iter().rposition(|&v| v >= 5)?;
            if columns < 42
                || ink < 20
                || gaps == 0
                || last - first < 8
                || peaks[first] < peaks[last] + 9
                || peaks[first..=last]
                    .windows(2)
                    .filter(|p| p[1] > p[0] + 3 || p[1] < 4)
                    .count()
                    > 2
            {
                return None;
            }
            Some((
                PixelRect {
                    x: if reverse { start - columns } else { start },
                    y: top,
                    width: columns,
                    height: bottom - top + 1,
                },
                first,
                last,
            ))
        };
        let (a, start, end) = flank(left, left - self.region.x, true)?;
        let (b, s, t) = flank(right, self.region.right() - right, false)?;
        (start.abs_diff(s) <= 3 && end.abs_diff(t) <= 4).then_some([a, b])
    }
}

pub(super) fn resolve(
    items: &mut Vec<RawElement>,
    clear: &mut Vec<PixelRect>,
    source: &[u8],
    stride: usize,
    region: PixelRect,
    rules: &[bool],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), InpaintError> {
    let paper = Paper {
        source,
        stride,
        region,
        rules,
    };
    for i in 0..items.len() {
        let r = items[i].rect;
        if items[i].kind != PlaceholderKind::TitleBar || r.width < 3 * r.height {
            continue;
        }
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        if r.height <= 26 && paragraph(items, r) {
            items[i].kind = PlaceholderKind::BodyBar;
        } else if (24..=46).contains(&r.height) {
            if let Some([a, b]) = paper.flanks(r) {
                if clear.len() + 2 > MAX_PLACEHOLDERS {
                    return Err(InpaintError::Budget);
                }
                items[i].rect.x = a.right();
                items[i].rect.width = b.x - a.right();
                clear.extend([a, b]);
            }
        }
    }
    items.retain(|item| {
        !clear.iter().any(|c| {
            let b = item.rect;
            b.x >= c.x.saturating_sub(2)
                && b.y >= c.y
                && b.right() <= c.right() + 2
                && b.bottom() <= c.bottom()
        })
    });
    Ok(())
}
