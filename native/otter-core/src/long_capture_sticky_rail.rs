//! A forum timeline can be well inside the selection. Verify its thin track,
//! wider thumb and disagreement with page motion before repairing a flat gutter.
use super::{check, AtomicBool, Error, Frame};

#[path = "long_capture_browser_rail.rs"]
mod browser;
pub(crate) use browser::track_start;

type Color = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rail {
    x: u32,
    left: u32,
    right: u32,
    bg: Color,
    buttons: Option<[u32; 4]>,
}

impl Rail {
    pub(crate) fn background(self, x: u32, y: u32) -> Option<Color> {
        ((self.left..self.right).contains(&x)
            || self
                .buttons
                .is_some_and(|[l, t, r, b]| (l..r).contains(&x) && (t..b).contains(&y)))
        .then_some(self.bg)
    }

    pub(crate) fn browser(self) -> bool {
        self.x == self.right
    }
}

fn pixel(f: &Frame, x: u32, y: u32) -> Color {
    let i = ((y * f.width + x) * 4) as usize;
    f.bytes()[i..i + 3].try_into().unwrap()
}

fn contrast(a: Color, b: Color) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

// Probe a bounded number of rows. Matching flanks must be the same background
// for the entire run, not merely similar to each other on individual scanlines.
fn track(f: &Frame, x: u32, bg: Color) -> bool {
    let n = f.height.min(96);
    let mut hits = 0;
    for i in 0..n {
        let y = i * f.height / n;
        if contrast(pixel(f, x, y), bg) >= 7
            && contrast(pixel(f, x - 7, y), bg) <= 3
            && contrast(pixel(f, x + 7, y), bg) <= 3
        {
            hits += 1;
        }
        if hits + (n - i - 1) < n / 3 {
            return false;
        }
    }
    hits >= n / 3
}

fn floating_thumb(a: &Frame, b: &Frame, x: u32, dy: i64, bg: Color) -> bool {
    let wide = |f: &Frame, y| {
        let center = pixel(f, x, y);
        contrast(center, bg) >= 14
            && [x - 1, x + 1]
                .into_iter()
                .all(|col| contrast(pixel(f, col, y), center) <= 3)
            && [x - 7, x + 7]
                .into_iter()
                .all(|col| contrast(pixel(f, col, y), bg) <= 3)
    };
    let mut run = 0;
    let mut widest = 0;
    let mut narrow = 0;
    let mut different = 0;
    for y in 0..a.height {
        if contrast(pixel(b, x, y), bg) >= 7
            && contrast(pixel(b, x - 2, y), bg) <= 3
            && contrast(pixel(b, x + 2, y), bg) <= 3
        {
            narrow += 1;
        }
        let prev = i64::from(y) + dy;
        // Compare the same document row, not an unrelated row of the old frame.
        let thumb =
            (0..i64::from(a.height)).contains(&prev) && (wide(a, prev as u32) || wide(b, y));
        run = if thumb { run + 1 } else { 0 };
        widest = widest.max(run);
        if thumb
            && (x - 2..=x + 2)
                .any(|col| contrast(pixel(a, col, prev as u32), pixel(b, col, y)) >= 7)
        {
            different += 1;
        }
    }
    widest >= 4 && different >= 3 && narrow >= a.height / 4
}

// Stop before an article, image, or real scrolling sidebar. A little ink in
// otherwise empty tiles is expected (date, ticks, buttons). World-locked ink
// is not: preserve the whole tile rather than guessing what is underneath.
fn gutter(
    a: &Frame,
    b: &Frame,
    x: u32,
    dy: i64,
    bg: Color,
    cancel: &AtomicBool,
) -> Result<Option<Rail>, Error> {
    let (w, h) = a.dimensions();
    let mut rail = Rail {
        x,
        left: x - 5,
        right: x + 6,
        bg,
        buttons: None,
    };
    let clean = |lo: u32, hi: u32| {
        let mut old_ink = 0;
        let mut ink = 0;
        let mut aligned = 0;
        let mut fixed = 0;
        // For small displacements sample close enough to observe the end of
        // a vertical stroke rather than just its self-overlapping interior.
        let n = h
            .div_ceil(dy.unsigned_abs().min(u64::from(h)) as u32)
            .clamp(256, 2048)
            .min(h);
        for i in 0..n {
            let y = i * h / n;
            let prev = i64::from(y) + dy;
            for col in lo..hi {
                let old = pixel(a, col, y);
                old_ink += u32::from(contrast(old, bg) > 4);
                let p = pixel(b, col, y);
                if contrast(p, bg) > 4 {
                    ink += 1;
                    fixed += u32::from(contrast(old, p) <= 3);
                    if (0..i64::from(h)).contains(&prev)
                        && contrast(pixel(a, col, prev as u32), p) <= 3
                    {
                        aligned += 1;
                    }
                }
            }
        }
        // Ink visible in only one exposure may belong to the first/last page
        // edge. Do not paint over it merely because it has no aligned partner.
        // A thin, stationary button edge can also match after shifting. Only
        // prefer it as chrome if the screen-space match is strictly stronger.
        let rim = fixed * 5 >= ink * 4 && fixed > aligned && ink * 8 <= n * (hi - lo);
        if (old_ink == 0) != (ink == 0)
            || ink.max(old_ink) * 5 >= n * (hi - lo)
            || (aligned >= 3 && aligned * 3 >= ink && !rim)
        {
            return None;
        }
        Some(ink != 0)
    };
    let left = x.saturating_sub((w / 55).clamp(8, 24));
    let right = w.min(x + (w / 5).clamp(48, 256));
    while rail.left > left {
        check(cancel)?;
        let next = left.max(rail.left.saturating_sub(6));
        if clean(next, rail.left).is_none() {
            break;
        }
        rail.left = next;
    }
    let mut last_ink = rail.right;
    while rail.right < right && rail.right - last_ink < 32 {
        check(cancel)?;
        let next = right.min(rail.right + 8);
        match clean(rail.right, next) {
            None => break,
            Some(true) => last_ink = next,
            Some(false) => {}
        }
        rail.right = next;
    }
    Ok((rail.left < x - 5 && rail.right > x + 6).then_some(rail))
}

pub(crate) fn detect(
    a: &Frame,
    b: &Frame,
    motion: (i64, i64),
    previous: Option<Rail>,
    cancel: &AtomicBool,
) -> Result<Option<Rail>, Error> {
    let (w, h) = a.dimensions();
    let (dx, dy) = motion;
    if dx != 0 || dy == 0 || w < 64 || h < 48 {
        return Ok(None);
    }
    if let Some(r) = previous.filter(|r| !r.browser()) {
        if track(b, r.x, r.bg) {
            return gutter(a, b, r.x, dy, r.bg, cancel);
        }
    }
    let mut candidates = 0;
    for x in w * 11 / 20..w - 7 {
        if x % 64 == 0 {
            check(cancel)?;
        }
        let bg = pixel(b, x - 7, h / 2);
        if !track(b, x, bg) || !track(a, x, bg) {
            continue;
        }
        if floating_thumb(a, b, x, dy, bg) {
            if let Some(r) = gutter(a, b, x, dy, bg, cancel)? {
                return Ok(Some(r));
            }
        }
        candidates += 1;
        if candidates == 12 {
            break;
        }
    }
    browser::detect(a, b, dy, previous, cancel)
}
