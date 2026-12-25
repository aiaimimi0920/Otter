//! A difficult pair needs distributed local support AND an independent A→C
//! registration. Never use velocity or an ambiguous match as a tie breaker.
use super::*;

fn blocks(a: &Frame, b: &Frame, (dx, dy): (i64, i64), mask: Option<&StickyMask>) -> u32 {
    let (w, h) = a.dimensions();
    let (ow, oh) = (w - dx.unsigned_abs() as u32, h - dy.unsigned_abs() as u32);
    if ow < 36 || oh < 36 {
        return 0;
    }
    let (a, b) = (a.bytes(), b.bytes());
    let stride = w as usize * 4;
    let mut votes = 0u32;
    for j in 0..16 {
        let mut valid = 0;
        let mut aligned = 0;
        for k in 0..36 {
            let x = dx.max(0) as u32 + ((j % 4 * 6 + k % 6) * 2 + 1) * (ow - 3) / 48;
            let y = dy.max(0) as u32 + ((j / 4 * 6 + k / 6) * 2 + 1) * (oh - 3) / 48;
            let (u, v) = ((i64::from(x) - dx) as u32, (i64::from(y) - dy) as u32);
            if mask.is_some_and(|m| {
                m.is_excluded_for_alignment(x, y, w, h) || m.is_excluded_for_alignment(u, v, w, h)
            }) {
                continue;
            }
            let (p, q) = (((y * w + x) * 4) as usize, ((v * w + u) * 4) as usize);
            if stationary(a, b, p, stride) || stationary(a, b, q, stride) {
                continue;
            }
            let mut gradient = 0;
            let mut residual = 0;
            for d in [0, 12, stride * 3] {
                for c in 0..3 {
                    gradient = gradient
                        .max(a[p + c].abs_diff(a[p + d + c]))
                        .max(b[q + c].abs_diff(b[q + d + c]));
                    residual = residual.max(a[p + d + c].abs_diff(b[q + d + c]));
                }
            }
            if gradient >= 12 {
                valid += 1;
                aligned += u32::from(residual <= 8);
            }
        }
        if valid >= 8 && aligned * 5 >= valid * 4 {
            votes |= 1 << j;
        }
    }
    votes
}

pub(in crate::long_capture) fn recover(
    pair: &[SpatialFrame],
    c: &Frame,
    axis: Axis,
    mask: Option<&StickyMask>,
    cancel: &AtomicBool,
) -> Result<Option<(i64, i64)>, Error> {
    let [a, b] = pair else { return Ok(None) };
    let search = Search {
        prior: None,
        animation: None,
        movement: (0, 0),
        velocity: (0, 0),
        auto: true,
        axis: Some(axis),
    };
    let ab = (b.x - a.x, b.y - a.y);
    if !search.accepts(ab.0, ab.1) || ab == (0, 0) {
        return Ok(None);
    }
    let peaks = search::peaks(&b.frame, c, None, search, cancel)?;
    let mut winner = None;
    // Peaks are bounded and deduplicated, but sorted by coordinate, not score.
    for offset in peaks.into_iter().filter(|&p| p != (0, 0)) {
        check(cancel)?;
        let votes = blocks(&b.frame, c, offset, mask);
        if votes.count_ones() < 8 {
            continue;
        }
        if winner.is_some() {
            return Ok(None);
        }
        if votes.count_ones() >= 10 && [0x33, 0xcc, 0x3300, 0xcc00].iter().all(|q| votes & q != 0) {
            winner = Some(offset);
        } else {
            return Ok(None);
        }
    }
    let Some((x, y)) = winner else {
        return Ok(None);
    };
    let ac = (ab.0 + x, ab.1 + y);
    if ac == (0, 0)
        || ac.0.unsigned_abs() * 100 > u64::from(c.width) * 65
        || ac.1.unsigned_abs() * 100 > u64::from(c.height) * 65
    {
        return Ok(None);
    }
    let verified = register(&a.frame, c, None, search, mask, cancel)?;
    Ok(matches!(verified,PanoramicMatch::Offset{dx,dy,..} if (dx,dy)==ac).then_some((x, y)))
}
