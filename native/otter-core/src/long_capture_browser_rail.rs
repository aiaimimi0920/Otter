//! A native scrollbar and stacked corner actions can border a moving list.
//! Do not let them vote for a full-height dock, or split buttons into glyphs.
use super::{check, contrast, pixel, AtomicBool, Color, Error, Frame, Rail};

// A solid outer rail with an inset, moving thumb. A vertical rule or the
// boundary of an ordinary page image must not count as a scrollbar.
pub(crate) fn track_start(a: &Frame, b: &Frame) -> Option<u32> {
    let (w, h) = a.dimensions();
    if w < 64 || h < 48 {
        return None;
    }
    let track = pixel(a, w - 1, h / 2);
    let solid = |x| {
        (0..48).all(|n| {
            [a, b]
                .iter()
                .all(|f| contrast(pixel(f, x, n * h / 48), track) <= 3)
        })
    };
    if !solid(w - 1) {
        return None;
    }
    for d in 4..=(w / 16).min(48) {
        let x = w - d;
        if contrast(pixel(a, x - 1, h / 2), track) < 20
            || !solid(x)
            || (0..48)
                .filter(|n| contrast(pixel(a, x - 1, n * h / 48), track) > 16)
                .count()
                < 40
        {
            continue;
        }
        let mid = w - d / 2;
        let mut moved = 0;
        let mut unchanged = 0;
        for y in (0..h).step_by(h.div_ceil(512) as usize) {
            let (p, q) = (pixel(a, mid, y), pixel(b, mid, y));
            if contrast(p, q) > 20 {
                moved += 1;
            }
            if contrast(p, track) < 5 && contrast(q, track) < 5 {
                unchanged += 1;
            }
        }
        if moved >= 2 && unchanged >= h.min(512) / 4 {
            return Some(x);
        }
    }
    None
}

fn buttons(
    a: &Frame,
    b: &Frame,
    right: u32,
    bg: Color,
    dy: i64,
    cancel: &AtomicBool,
) -> Result<Option<[u32; 4]>, Error> {
    let (w, h) = a.dimensions();
    let (mut l, mut t, mut r, mut bottom) = (right, h, 0, 0);
    let (mut ink, mut displaced) = (0, 0);
    // Search inwards only through clean paper. Require a closed margin on
    // every side and exact screen stability throughout the control stack.
    for x in (right.saturating_sub((w / 7).min(240))..right).rev() {
        check(cancel)?;
        for y in h / 2..h {
            let p = pixel(a, x, y);
            let q = pixel(b, x, y);
            if contrast(p, q) > 4 {
                return Ok(None);
            }
            if contrast(p, bg) <= 4 {
                continue;
            }
            if x + 3 >= right || y < h / 2 + 3 || y + 3 >= h {
                return Ok(None);
            }
            l = x;
            r = r.max(x + 1);
            t = t.min(y);
            bottom = bottom.max(y + 1);
            if contrast(p, bg) > 24 {
                ink += 1;
                if [dy, -dy].into_iter().any(|d| {
                    let other = i64::from(y) + d;
                    (0..i64::from(h)).contains(&other)
                        && contrast(pixel(a, x, other as u32), q) > 16
                }) {
                    displaced += 1;
                }
            }
        }
        if l >= x + 4 && r != 0 {
            // A space before a badge or the last word of a link also makes
            // a closed rectangle. Look for a stationary baseline beside it.
            let height = bottom - t;
            let attached = height <= r - l + 8
                && (t..bottom)
                    .filter(|&y| {
                        (l.saturating_sub(height.clamp(12, 48) * 2)..l).any(|u| {
                            let p = pixel(a, u, y);
                            contrast(p, bg) > 24 && contrast(p, pixel(b, u, y)) <= 4
                        })
                    })
                    .count() as u32
                    * 3
                    >= height;
            return Ok((r - l >= 6
                && !attached
                && r - l <= height * 2
                && r - l <= w / 10
                && bottom - t >= 8
                && bottom - t <= h / 3
                && ink >= 16
                && displaced >= 6)
                .then_some([l, t, r, bottom]));
        }
    }
    Ok(None)
}

pub(super) fn detect(
    a: &Frame,
    b: &Frame,
    dy: i64,
    previous: Option<Rail>,
    cancel: &AtomicBool,
) -> Result<Option<Rail>, Error> {
    let (w, h) = a.dimensions();
    // A final short step may not move the thumb even one pixel. Verify both
    // rims before scanning for buttons, or the rail becomes their background.
    let left = track_start(a, b)
        .or_else(|| {
            let old = previous.filter(|r| r.browser() && r.left < w)?;
            let track = pixel(a, w - 1, h / 2);
            (0..h)
                .all(|y| {
                    [old.left, w - 1]
                        .into_iter()
                        .all(|x| contrast(pixel(b, x, y), track) <= 3)
                })
                .then_some(old.left)
        })
        .unwrap_or(w);
    let bg = pixel(a, left - 1, h / 2);
    let buttons = buttons(a, b, left, bg, dy, cancel)?;
    if left == w && buttons.is_none() {
        return Ok(None);
    }
    Ok(Some(Rail {
        x: w,
        left,
        right: w,
        bg,
        buttons,
    }))
}
