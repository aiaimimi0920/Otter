//! Outer-box resizing, step translation, and BGRA gap masking for orthogonal boolean regions.
use super::{BooleanOp, EvaluatedRegion, GapFill, Occupancy, Step};
use std::ops::Range;

pub(super) fn clip_rect(r: [i32; 4], limit: [i32; 2]) -> Option<[i32; 4]> {
    let [l, t, rx, b] = [0, 1, 2, 3].map(|i| r[i].clamp(0, limit[i & 1].max(0)));
    (l < rx && t < b).then_some([l, t, rx, b])
}

pub fn resize_outer(
    steps: &[Step],
    bbox: [i32; 4],
    handle: usize,
    dx: i32,
    dy: i32,
    limit: [i32; 2],
) -> Vec<Step> {
    if handle >= 8 || clip_rect(bbox, limit) != Some(bbox) || (dx, dy) == (0, 0) {
        return steps.to_vec();
    }
    let edge =
        |cond, v: i32, d: i32, lo, hi| if cond { v.saturating_add(d) } else { v }.clamp(lo, hi);
    let build = |sx: i32, sy: i32| -> Vec<Step> {
        let [bl, bt, br, bb] = bbox;
        let nl = edge(matches!(handle, 0 | 6 | 7), bl, sx, 0, br - 1);
        let nt = edge(matches!(handle, 0..=2), bt, sy, 0, bb - 1);
        let nr = edge(matches!(handle, 2..=4), br, sx, nl + 1, limit[0]);
        let nb = edge(matches!(handle, 4..=6), bb, sy, nt + 1, limit[1]);
        steps
            .iter()
            .enumerate()
            .filter_map(|(i, &step)| {
                // Keep Subtract steps anchored in screen-local coordinates so privacy holes never shift.
                if step.op == BooleanOp::Subtract {
                    return Some(step);
                }
                let r = step.rect;
                let mut rect = [
                    if r[0] == bl { nl } else { r[0].max(nl) },
                    if r[1] == bt { nt } else { r[1].max(nt) },
                    if r[2] == br { nr } else { r[2].min(nr) },
                    if r[3] == bb { nb } else { r[3].min(nb) },
                ];
                // A later explicit refill inside a hole does not authorize
                // widening that refill into the rest of the hidden area.
                for edge in 0..4 {
                    if if edge < 2 {
                        rect[edge] >= r[edge]
                    } else {
                        rect[edge] <= r[edge]
                    } {
                        continue;
                    }
                    let mut strip = rect;
                    strip[edge ^ 2] = r[edge];
                    if steps[..i]
                        .iter()
                        .any(|old| old.op == BooleanOp::Subtract && intersects(strip, old.rect))
                    {
                        rect[edge] = r[edge];
                    }
                }
                (rect[2] > rect[0] && rect[3] > rect[1]).then_some(Step { op: step.op, rect })
            })
            .collect()
    };
    let full = build(dx, dy);
    if full == steps
        || Occupancy::build(&full, limit, None)
            .grid
            .into_iter()
            .any(|on| on)
    {
        return full;
    }
    // Ordered Union/Subtract and mixed-axis corner motion need not be monotone.
    // Reject the empty frame rather than binary-searching that predicate.
    steps.to_vec()
}

fn intersects(a: [i32; 4], b: [i32; 4]) -> bool {
    (0..2).all(|axis| a[axis].max(b[axis]) < a[axis + 2].min(b[axis + 2]))
}

pub fn translate_steps(steps: &[Step], b: [i32; 4], dx: i32, dy: i32, lim: [i32; 2]) -> Vec<Step> {
    if clip_rect(b, lim) != Some(b) || (dx, dy) == (0, 0) {
        return steps.to_vec();
    }
    let cdx = dx.clamp(-b[0], lim[0] - b[2]);
    let cdy = dy.clamp(-b[1], lim[1] - b[3]);
    steps
        .iter()
        .map(|&s| Step {
            op: s.op,
            rect: [0, 1, 2, 3].map(|i| s.rect[i].saturating_add([cdx, cdy][i & 1])),
        })
        .collect()
}

/// Visit disjoint unselected ranges in capture-local coordinates, one Y slab
/// at a time. Avoid scanning every region span on every physical pixel row.
pub fn gap_rows(
    eval: &EvaluatedRegion,
    size: (u32, u32),
    mut band: impl FnMut(Range<usize>, &[Range<usize>]) -> bool,
) -> bool {
    gap_rows_dyn(eval, size, &mut band)
}

#[inline(never)]
fn gap_rows_dyn(
    eval: &EvaluatedRegion,
    size: (u32, u32),
    band: &mut dyn FnMut(Range<usize>, &[Range<usize>]) -> bool,
) -> bool {
    let Some([ox, oy, or, ob]) = eval.outer_bounds else {
        return false;
    };
    let (w, h) = (size.0 as usize, size.1 as usize);
    if w == 0
        || h == 0
        || or.checked_sub(ox).and_then(|n| usize::try_from(n).ok()) != Some(w)
        || ob.checked_sub(oy).and_then(|n| usize::try_from(n).ok()) != Some(h)
        || eval.spans.is_empty()
    {
        return false;
    }
    let mut events = Vec::with_capacity(eval.spans.len() * 2);
    for &[l, t, r, b] in &eval.spans {
        if l < ox || r > or || t < oy || b > ob || l >= r || t >= b {
            return false;
        }
        let (l, r) = ((l - ox) as usize, (r - ox) as usize);
        events.push(((t - oy) as usize, true, l, r));
        events.push(((b - oy) as usize, false, l, r));
    }
    let mut order: Vec<u128> = events
        .iter()
        .enumerate()
        .map(|(idx, &(y, start, l, _))| {
            ((y as u128) << 96) | ((u128::from(start)) << 64) | ((l as u128) << 32) | (idx as u128)
        })
        .collect();
    crate::sort::u128s(&mut order);
    let mut edges = Vec::<(usize, usize)>::new();
    let mut gaps = Vec::new();
    let mut pos = 0;
    let mut y = 0;
    while y < h {
        while let Some(&key) = order.get(pos) {
            let ev = events[key as u32 as usize];
            if ev.0 != y {
                break;
            }
            pos += 1;
            let (_, start, left, right) = ev;
            let valid = match edges.binary_search_by_key(&left, |&(l, _)| l) {
                Err(i) if start => {
                    edges.insert(i, (left, right));
                    true
                }
                Ok(i) if !start && edges[i].1 == right => {
                    edges.remove(i);
                    true
                }
                _ => false,
            };
            if !valid {
                return false;
            }
        }
        let end = order
            .get(pos)
            .map_or(h, |&key| events[key as u32 as usize].0);
        let mut x = 0;
        gaps.clear();
        for &(l, r) in &edges {
            if l < x {
                return false;
            }
            if l > x {
                gaps.push(x..l);
            }
            x = r;
        }
        if x < w {
            gaps.push(x..w);
        }
        if !band(y..end, &gaps) {
            return false;
        }
        y = end;
    }
    true
}

pub fn apply_mask_bgra(
    eval: &EvaluatedRegion,
    pixels: &mut [u8],
    size: (u32, u32),
    gap: GapFill,
) -> bool {
    apply_mask_bgra_cancellable(
        eval,
        pixels,
        size,
        gap,
        crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
    )
}

pub fn apply_mask_bgra_cancellable(
    eval: &EvaluatedRegion,
    pixels: &mut [u8],
    size: (u32, u32),
    gap: GapFill,
    mut cancelled: impl FnMut() -> bool,
) -> bool {
    let Some(stride) = (size.0 as usize).checked_mul(4) else {
        return false;
    };
    if stride.checked_mul(size.1 as usize) != Some(pixels.len()) {
        return false;
    }
    let fill = [[0; 4], [255; 4], [39, 24, 17, 255]][gap as usize];
    gap_rows(eval, size, |ys, gaps| {
        for y in ys {
            if cancelled() {
                return false;
            }
            for gap in gaps {
                pixels[y * stride + gap.start * 4..y * stride + gap.end * 4]
                    .chunks_exact_mut(4)
                    .for_each(|p| p.copy_from_slice(&fill));
            }
        }
        true
    })
}
