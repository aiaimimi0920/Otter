//! Bounded shift proposals. Intersect vertical probes on the old image with
//! horizontal probes on the new one: their intersections survive arbitrary
//! integer translations, without visiting every overlap at every displacement.
use super::*;
use std::collections::HashMap;
type Offset = (i64, i64);

fn signature(frame: &Frame, x: usize, y: usize) -> Option<u64> {
    let s = frame.width as usize * 4;
    let b = &frame.bytes()[s * y + x * 4..];
    let mut hash = 0u64;
    let mut contrast = 0;
    // Relative, quantized channel differences survive small repaints. This
    // descriptor proposes offsets only; acceptance still uses original RGB.
    for i in [4, 3 * s, s + 12, 5 * s + 8, 5 * 4] {
        for c in 0..3 {
            let d = i16::from(b[i + c]) - i16::from(b[c]);
            contrast = contrast.max(d.unsigned_abs());
            hash = (hash << 4) | ((d + 136) >> 4).clamp(0, 15) as u64;
        }
    }
    (contrast >= 6).then_some(hash)
}

// Limit both the number of probes and the fan-out per patch. Common glyphs
// or a tiled background cannot generate an unbounded cross product.
#[derive(Default)]
struct Hits {
    points: [(u16, u16); 4],
    n: usize,
}

// A full-height sidebar can corrupt every row hash even when most of the
// article is visible. Probe tracks across the motion axis once and use the
// same moving tracks in both frames. Full RGB still decides the actual match.
fn moving_tracks(prev: &Frame, curr: &Frame, vertical: bool) -> (u32, u32, Vec<usize>) {
    let (w, h) = prev.dimensions();
    let (lines, span, stride, step) = if vertical {
        (h, w, w * 4, 4)
    } else {
        (w, h, 4, w * 4)
    };
    let (a, b) = (prev.bytes(), curr.bytes());
    let samples = span.min(48);
    let probes = lines.min(64);
    let tracks = (0..samples)
        .map(|i| ((i * span + (i * 17 + 3) % span) / samples * step) as usize)
        .filter(|&offset| {
            (0..probes).any(|i| {
                let line = (i * lines + (i * 29 + 7) % lines) / probes;
                let p = offset + (line * stride) as usize;
                a[p..p + 3] != b[p..p + 3]
            })
        })
        .collect();
    (lines, stride, tracks)
}

// Sparse text often repeats every small patch. Vote with a whole scanline's
// ordered sample as well; repeated lines contribute competing hypotheses.
fn scanlines(
    frame: &Frame,
    lines: u32,
    stride: u32,
    tracks: &[usize],
    cancel: &AtomicBool,
) -> Result<Vec<u64>, Error> {
    let mut signatures = Vec::with_capacity(lines as usize);
    let pixels = frame.bytes();
    for line in 0..lines {
        check(cancel)?;
        let mut hash = 1u64;
        let mut varied = false;
        let mut last = 0;
        for (i, &offset) in tracks.iter().enumerate() {
            let pos = offset + (line * stride) as usize;
            let v = u32::from_le_bytes([pixels[pos], pixels[pos + 1], pixels[pos + 2], 0]);
            varied |= i > 0 && last != v;
            last = v;
            hash = hash.wrapping_mul(16777619) ^ u64::from(v);
        }
        signatures.push(if varied { hash } else { 0 });
    }
    Ok(signatures)
}

fn axial_votes(
    prev: &Frame,
    curr: &Frame,
    search: Search,
    votes: &mut HashMap<Offset, u32>,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    for vertical in [true, false] {
        if search.auto
            && search
                .axis
                .is_some_and(|a| (a == Axis::Vertical) != vertical)
        {
            continue;
        }
        let (count, stride, tracks) = moving_tracks(prev, curr, vertical);
        if tracks.len() < 2 {
            continue;
        }
        let old = scanlines(prev, count, stride, &tracks, cancel)?;
        let new = scanlines(curr, count, stride, &tracks, cancel)?;
        vote_lines(&old, &new, vertical, votes);
    }
    Ok(())
}

fn vote_lines(old: &[u64], new: &[u64], vertical: bool, votes: &mut HashMap<Offset, u32>) {
    let mut lines = HashMap::<u64, Vec<i64>>::new();
    for (i, &key) in old.iter().enumerate() {
        if key != 0 && key != new[i] {
            lines.entry(key).or_default().push(i as i64);
        }
    }
    for (i, &key) in new.iter().enumerate() {
        if key == 0 || key == old[i] {
            continue;
        }
        let Some(matches) = lines.get(&key) else {
            continue;
        };
        if matches.len() > 64 {
            continue;
        }
        for j in matches {
            let d = j - i as i64;
            if d.unsigned_abs() * 100 <= old.len() as u64 * 65 {
                *votes
                    .entry(if vertical { (0, d) } else { (d, 0) })
                    .or_default() += 1;
            }
        }
    }
}

type Runs = HashMap<i64, (i64, i64, u32)>;

// Only one-to-one scanlines establish reading order, never a repeated glyph.
fn distinctive_runs(
    a: &Frame,
    b: &Frame,
    vertical: bool,
    delta: i64,
    prior: Option<&Frame>,
    known: bool,
    cancel: &AtomicBool,
) -> Result<(Runs, u32), Error> {
    // The wrapped part can travel farther than the 65% search radius, so
    // an absent opposite peak does not rule out crossed runs.
    let (n, stride, tracks) = moving_tracks(a, b, vertical);
    if tracks.len() < 4 || (tracks.len() > 36 && !known) {
        return Ok((Runs::new(), 0));
    }
    let old = scanlines(a, n, stride, &tracks, cancel)?;
    let new = scanlines(b, n, stride, &tracks, cancel)?;
    let unique = |lines: &[u64]| {
        let mut map = HashMap::new();
        for (i, &key) in lines.iter().enumerate() {
            if key != 0 {
                map.entry(key).and_modify(|p| *p = -1).or_insert(i as i64);
            }
        }
        map
    };
    let previous = unique(&old);
    let mut runs = HashMap::new();
    let mut stationary = 0;
    for (key, y) in unique(&new) {
        let Some(&x) = previous.get(&key) else {
            continue;
        };
        if x < 0 || y < 0 {
            continue;
        }
        if x == y {
            // The leading strip should be new. Distinctive ink there that
            // moved last time but now stays put is not a fixed toolbar,
            // even if the ticker happens to match the last scroll speed.
            if !(0..i64::from(n)).contains(&(y + delta)) {
                if let Some(prior) = prior {
                    let start = y as usize * stride as usize;
                    if tracks.iter().any(|&t| {
                        let i = start + t;
                        prior.bytes()[i..i + 3] != a.bytes()[i..i + 3]
                    }) {
                        stationary += 1;
                    }
                }
            }
            continue;
        }
        let (lo, hi, count) = runs.entry(x - y).or_insert((x, x, 0));
        *lo = (*lo).min(x);
        *hi = (*hi).max(x);
        *count += 1;
    }
    // Both the candidate and its counterexample need independent rows.
    runs.retain(|_, r| r.2 >= 8);
    Ok((runs, stationary))
}

fn crossed(runs: &Runs, delta: i64, lo: i64, hi: i64) -> bool {
    runs.iter().any(|(&other, &(first, last, _))| {
        other.signum() != delta.signum()
            && ((last < lo && first - other > hi - delta)
                || (first > hi && last - other < lo - delta))
    })
}

// A rolling feed may occupy the entire overlap of a short crop. Even a
// perfect SAD match then follows the feed. A veto requests another
// observation, never a dead-reckoned offset.
pub(super) fn local_motion(
    a: &Frame,
    b: &Frame,
    p: Offset,
    search: Search,
    cancel: &AtomicBool,
) -> Result<bool, Error> {
    if search.movement != (0, 0) || (p.0 == 0) == (p.1 == 0) {
        return Ok(false);
    }
    let vertical = p.0 == 0;
    let delta = p.0 + p.1;
    let n = if vertical { a.height } else { a.width };
    let (runs, stationary) = distinctive_runs(
        a,
        b,
        vertical,
        delta,
        search.prior,
        search.animation.is_some(),
        cancel,
    )?;
    let Some(&(lo, hi, _)) = runs.get(&delta) else {
        return Ok(false);
    };
    if stationary >= 8 {
        return Ok(true);
    }
    if let Some(rect) = search.animation.filter(|_| search.velocity != p) {
        let (start, end) = if vertical {
            (rect.y, rect.end_y)
        } else {
            (rect.x, rect.end_x)
        };
        let advance = if vertical {
            search.velocity.1
        } else {
            search.velocity.0
        };
        // A short run straddling the last newly exposed strip might be
        // the continuation of a clipped ticker. Don't extend that guess
        // over a run spanning most of the overlap with independent ink.
        let short = (hi - lo + 1) * 3 < (i64::from(n) - delta.abs()) * 2;
        let extends_left = short && advance < 0 && start <= -advance;
        let extends_right = short && advance > 0 && end >= i64::from(n) - advance;
        if lo < end && hi >= start && (lo >= start || extends_left) && (hi < end || extends_right) {
            return Ok(true);
        }
    }
    Ok(crossed(&runs, delta, lo, hi))
}

// During a retry a second rotation can push the wrapped part out of view.
// Remember only the contradicted interval in the last accepted frame.
pub(in crate::long_capture) fn retry_strip(
    a: &Frame,
    b: &Frame,
    axis: Axis,
    cancel: &AtomicBool,
) -> Result<Option<carousel::Rect>, Error> {
    let vertical = axis == Axis::Vertical;
    let (runs, _) = distinctive_runs(a, b, vertical, 0, None, true, cancel)?;
    // Bound the pairwise check even for unrelated, shuffled input.
    if runs.len() > 16 {
        return Ok(None);
    }
    let (w, h) = (i64::from(a.width), i64::from(a.height));
    let (mut start, mut end) = (w.max(h), 0);
    for (&d, &(lo, hi, _)) in &runs {
        if crossed(&runs, d, lo, hi) {
            start = start.min(lo);
            end = end.max(hi + 1);
        }
    }
    if start >= end {
        return Ok(None);
    }
    let pad = (if vertical { h } else { w }) / 16;
    let (x, y, end_x, end_y) = if vertical {
        (0, start - pad, w, end + pad)
    } else {
        (start - pad, 0, end + pad, h)
    };
    Ok(Some(carousel::Rect { x, y, end_x, end_y }))
}

// When a list docks mid-scroll the two columns have different translations.
// Require a distinct body peak; a repeated text line alone is not a match.
pub(super) fn body_shift(
    a: &Frame,
    b: &Frame,
    side: super::super::sticky::sidebar::Column,
    cancel: &AtomicBool,
) -> Result<Option<i64>, Error> {
    let (count, stride, mut tracks) = moving_tracks(a, b, true);
    tracks.retain(|&p| !side.contains((p / 4) as u32));
    if tracks.len() < 4 {
        return Ok(None);
    }
    let old = scanlines(a, count, stride, &tracks, cancel)?;
    let new = scanlines(b, count, stride, &tracks, cancel)?;
    let mut votes = HashMap::new();
    vote_lines(&old, &new, true, &mut votes);
    let Some((&(_, dy), &n)) = votes.iter().max_by_key(|p| p.1) else {
        return Ok(None);
    };
    Ok((n >= 12 && votes.iter().all(|(&(_, v), &m)| v == dy || m * 2 < n)).then_some(dy))
}

pub(super) fn peaks(
    prev: &Frame,
    curr: &Frame,
    pyramids: Option<(&PyramidFrame, &PyramidFrame)>,
    search: Search,
    cancel: &AtomicBool,
) -> Result<Vec<Offset>, Error> {
    let (w, h) = prev.dimensions();
    let valid = |(x, y): Offset| {
        x.unsigned_abs() * 100 <= u64::from(w) * 65
            && y.unsigned_abs() * 100 <= u64::from(h) * 65
            && search.accepts(x, y)
    };
    let mut votes = HashMap::<Offset, u32>::new();
    if search.movement == (0, 0) {
        axial_votes(prev, curr, search, &mut votes, cancel)?;
    }
    // Skip crossing-patch indexing in 2D only for a dominant axial peak
    // with byte-exact overlap. Keep other peaks for the ambiguity check.
    let mut verified_axis = false;
    if !search.auto {
        if let Some((&(x, y), &n)) = votes.iter().max_by_key(|p| p.1) {
            if n >= 32 && n * 2 > votes.values().sum::<u32>() {
                verified_axis = exact_step(prev, curr, (x, y), cancel)?;
            }
        }
    }
    if !verified_axis && (!search.auto || !votes.iter().any(|(&p, &n)| p != (0, 0) && n >= 8)) {
        let (nx, ny) = (w.saturating_sub(5) as usize, h.saturating_sub(5) as usize);
        let mut index = HashMap::<u64, Hits>::new();
        let sx = nx.div_ceil(36).max((nx * ny).div_ceil(60000)).max(1);
        let sy = ny.div_ceil(36).max((nx * ny).div_ceil(60000)).max(1);
        for y in 0..ny {
            check(cancel)?;
            for x in (sx / 2..nx).step_by(sx) {
                if let Some(hash) = signature(prev, x, y) {
                    let bucket = index.entry(hash).or_default();
                    if bucket.n < bucket.points.len() {
                        bucket.points[bucket.n] = (x as u16, y as u16);
                    }
                    bucket.n += 1;
                }
            }
        }
        for y in (sy / 2..ny).step_by(sy) {
            check(cancel)?;
            for x in 0..nx {
                let Some(bucket) = signature(curr, x, y).and_then(|hash| index.get(&hash)) else {
                    continue;
                };
                if bucket.n > bucket.points.len() {
                    continue;
                }
                for &(px, py) in &bucket.points[..bucket.n] {
                    let offset = (i64::from(px) - x as i64, i64::from(py) - y as i64);
                    if valid(offset) {
                        *votes.entry(offset).or_default() += 1;
                    }
                }
            }
        }
    }
    let mut ranked: Vec<_> = votes.into_iter().filter(|(_, n)| *n >= 2).collect();
    ranked.sort_unstable_by_key(|&(p, n)| (std::cmp::Reverse(n), p != search.velocity, p));
    let strong = ranked.iter().any(|&(p, n)| p != (0, 0) && n >= 8);
    let mut peaks: Vec<_> = ranked.into_iter().take(8).map(|(p, _)| p).collect();
    for p in [search.movement, search.velocity, (0, 0)] {
        if valid(p) {
            peaks.push(p);
        }
    }
    if !strong {
        // Exact scanlines and crossing patches resolve ordinary scrolling
        // without allocating or walking a full pair of luma/Sobel pyramids.
        let built;
        let (a, b) = if let Some(pair) = pyramids {
            pair
        } else {
            built = (
                PyramidFrame::build(prev, cancel)?,
                PyramidFrame::build(curr, cancel)?,
            );
            (&built.0, &built.1)
        };
        // Repeated text can leave too few distinctive patches. In 1D score
        // the possible axes independently, even before the first axis lock.
        let mut axes: [Vec<i64>; 2] = [Vec::new(), Vec::new()];
        for (i, axis) in [Axis::Horizontal, Axis::Vertical].into_iter().enumerate() {
            if search.auto && search.axis.is_some_and(|a| a != axis) {
                continue;
            }
            let limit = if i == 0 { a.w } else { a.h };
            let limit = i64::from(limit) * 65 / 100;
            let mut scores = Vec::new();
            for d in -limit..=limit {
                check(cancel)?;
                let (dx, dy) = if i == 0 { (d, 0) } else { (0, d) };
                if let Some(score) = coarse(a, b, dx, dy) {
                    scores.push((score, d));
                }
            }
            scores.sort_unstable();
            for (_, d) in scores {
                let base = d * i64::from(PYRAMID_SCALE);
                if axes[i].iter().any(|&other| other.abs_diff(base) < 12) {
                    continue;
                }
                axes[i].push(base);
                for step in base - 6..=base + 6 {
                    let p = if i == 0 {
                        (step, search.movement.1)
                    } else {
                        (search.movement.0, step)
                    };
                    if valid(p) {
                        peaks.push(p);
                    }
                }
                if axes[i].len() == 3 {
                    break;
                }
            }
        }
        if !search.auto {
            let mut neighbors = Vec::new();
            for (x, y) in coarse_2d(a, b, search.velocity, cancel)? {
                for dx in x - 6..=x + 6 {
                    check(cancel)?;
                    for dy in y - 6..=y + 6 {
                        if valid((dx, dy)) {
                            if let Some(score) =
                                fine_sad(prev, curr, dx, dy, None, 10, search.movement == (0, 0))
                            {
                                neighbors.push((score, dx, dy));
                            }
                        }
                    }
                }
            }
            neighbors.sort_by(|a, b| a.0.total_cmp(&b.0));
            peaks.extend(neighbors.into_iter().take(8).map(|(_, x, y)| (x, y)));
        }
    }
    peaks.sort_unstable();
    peaks.dedup();
    Ok(peaks)
}

// Search both dimensions together: the best row at x=0 and column at y=0
// generally have nothing to do with a diagonal shift. Limit coarse scoring
// to ~4K positions for large viewports, then halve the stride near the peaks.
fn coarse_2d(
    a: &PyramidFrame,
    b: &PyramidFrame,
    velocity: Offset,
    cancel: &AtomicBool,
) -> Result<Vec<Offset>, Error> {
    let (lx, ly) = (i64::from(a.w) * 65 / 100, i64::from(a.h) * 65 / 100);
    let scale = i64::from(PYRAMID_SCALE);
    let mut step = ((lx.max(ly) + 31) / 32).max(1);
    let mut centers = vec![(0, 0)];
    let mut radius = lx.max(ly);
    loop {
        let mut scores = Vec::new();
        for (cx, cy) in centers.drain(..) {
            for x in ((cx - radius).max(-lx)..=(cx + radius).min(lx)).step_by(step as usize) {
                check(cancel)?;
                for y in ((cy - radius).max(-ly)..=(cy + radius).min(ly)).step_by(step as usize) {
                    if let Some(score) = coarse(a, b, x, y) {
                        let distance = (x * scale)
                            .abs_diff(velocity.0)
                            .saturating_add((y * scale).abs_diff(velocity.1));
                        scores.push((score, distance, x, y));
                    }
                }
            }
        }
        scores.sort_unstable();
        for (_, _, x, y) in scores {
            if centers
                .iter()
                .all(|&(u, v)| (x - u).abs().max((y - v).abs()) > step)
            {
                centers.push((x, y));
                if centers.len() == 3 {
                    break;
                }
            }
        }
        if step == 1 || centers.is_empty() {
            break;
        }
        radius = step;
        step = (step + 1) / 2;
    }
    Ok(centers
        .into_iter()
        .map(|(x, y)| (x * scale, y * scale))
        .collect())
}

fn coarse(a: &PyramidFrame, b: &PyramidFrame, dx: i64, dy: i64) -> Option<u64> {
    let (w, h) = (
        a.w - dx.unsigned_abs() as u32,
        a.h - dy.unsigned_abs() as u32,
    );
    let (nx, ny) = (w.min(16), h.min(16));
    let mut sum = 0u64;
    let mut count = 0;
    for j in 0..ny {
        let y = dy.max(0) as u32 + (2 * j + 1) * h / (2 * ny);
        for i in 0..nx {
            let x = dx.max(0) as u32 + (2 * i + 1) * w / (2 * nx);
            let p = (y * a.w + x) as usize;
            let q = (p as i64 - dy * i64::from(b.w) - dx) as usize;
            if a.grad[p].max(b.grad[q]) < 2 && a.luma[p].abs_diff(b.luma[q]) < 3 {
                continue;
            }
            sum +=
                u64::from(a.luma[p].abs_diff(b.luma[q])) + u64::from(a.grad[p].abs_diff(b.grad[q]));
            count += 1;
        }
    }
    (count >= 4).then(|| sum * 256 / count)
}
