//! 2-level pyramid (`1/4` luminance + Sobel gradient magnitude) 2D panoramic registration
//! with velocity-neighborhood priority, uniqueness ratio gate, and local anchor loop-closure.
use super::{carousel, sticky::StickyMask, ApproximateMatch, Axis, Error, Frame, SpatialFrame};
use std::sync::atomic::{AtomicBool, Ordering};

pub const PYRAMID_SCALE: u32 = 4;
pub const MAX_MEAN_ERROR: f32 = 6.5;
pub const UNIQUENESS_RATIO: f32 = 1.25;

#[derive(Debug)]
pub struct PyramidFrame {
    pub w: u32,
    pub h: u32,
    pub luma: Vec<u8>,
    pub grad: Vec<u8>,
    _lease: crate::byte_budget::Lease,
}

impl PyramidFrame {
    pub fn build(frame: &Frame, cancel: &AtomicBool) -> Result<Self, Error> {
        check(cancel)?;
        let (fw, fh) = frame.dimensions();
        let w = (fw / PYRAMID_SCALE).max(2);
        let h = (fh / PYRAMID_SCALE).max(2);
        let n = (w as usize) * (h as usize);
        let lease = crate::pixels::reserve(n * 2).ok_or(Error::Budget)?;
        let mut luma = vec![0u8; n];
        let src = frame.bytes();
        let scale = PYRAMID_SCALE as usize;
        for py in 0..h as usize {
            check(cancel)?;
            for px in 0..w as usize {
                let mut sum = 0u32;
                let mut cnt = 0u32;
                for dy in 0..scale {
                    let sy = py * scale + dy;
                    if sy >= fh as usize {
                        continue;
                    }
                    let row = sy * fw as usize * 4;
                    for dx in 0..scale {
                        let sx = px * scale + dx;
                        if sx >= fw as usize {
                            continue;
                        }
                        let i = row + sx * 4;
                        let l = (29 * u32::from(src[i])
                            + 150 * u32::from(src[i + 1])
                            + 77 * u32::from(src[i + 2]))
                            >> 8;
                        sum += l;
                        cnt += 1;
                    }
                }
                luma[py * w as usize + px] = if cnt > 0 { (sum / cnt) as u8 } else { 0 };
            }
        }
        let mut grad = vec![0u8; n];
        for py in 1..h.saturating_sub(1) as usize {
            for px in 1..w.saturating_sub(1) as usize {
                let at = |x: usize, y: usize| luma[y * w as usize + x] as i32;
                let gx = -at(px - 1, py - 1) + at(px + 1, py - 1) - 2 * at(px - 1, py)
                    + 2 * at(px + 1, py)
                    - at(px - 1, py + 1)
                    + at(px + 1, py + 1);
                let gy = -at(px - 1, py - 1) - 2 * at(px, py - 1) - at(px + 1, py - 1)
                    + at(px - 1, py + 1)
                    + 2 * at(px, py + 1)
                    + at(px + 1, py + 1);
                let mag = ((gx.abs() + gy.abs()) >> 2).clamp(0, 255) as u8;
                grad[py * w as usize + px] = mag;
            }
        }
        Ok(Self {
            w,
            h,
            luma,
            grad,
            _lease: lease,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanoramicMatch {
    Duplicate,
    Offset { dx: i64, dy: i64, mean_error: f32 },
    Rejected(ApproximateMatch),
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

#[path = "long_capture_consensus.rs"]
mod consensus;
#[path = "long_capture_panoramic_search.rs"]
mod search;
pub(super) use consensus::recover;
pub(super) use search::retry_strip;

/// The only permitted page translations in Auto are along one axis. Physical
/// viewport steps are separate from content motion, including after axis lock.
#[derive(Clone, Copy)]
pub(super) struct Search<'a> {
    pub prior: Option<&'a Frame>,
    pub animation: Option<carousel::Rect>,
    pub axis: Option<Axis>,
    pub auto: bool,
    pub movement: (i64, i64),
    pub velocity: (i64, i64),
}
impl Search<'_> {
    fn accepts(self, dx: i64, dy: i64) -> bool {
        if !self.auto {
            return true;
        }
        (dx == self.movement.0 && self.axis != Some(Axis::Horizontal))
            || (dy == self.movement.1 && self.axis != Some(Axis::Vertical))
    }
}

// Compare the entire three-point patch at *screen* coordinates. A large
// floating panel can dominate both the first match and the zero-shift vote
// before we have any registered frames for the export filter.
pub(super) fn stationary(a: &[u8], b: &[u8], p: usize, stride: usize) -> bool {
    for i in [p, p + 12, p + stride * 3] {
        if a[i].abs_diff(b[i]) > 5
            || a[i + 1].abs_diff(b[i + 1]) > 5
            || a[i + 2].abs_diff(b[i + 2]) > 5
        {
            return false;
        }
    }
    true
}

// Compare textured pixels as well as the uniform background: an overlap of
// blank margins must not outrank aligned text. Bound the influence of chrome
// before we have the three distinct samples needed to learn a sticky mask.
fn fine_sad(
    prev: &Frame,
    curr: &Frame,
    dx: i64,
    dy: i64,
    mask: Option<&StickyMask>,
    samples: u32,
    same_view: bool,
) -> Option<f32> {
    let (w, h) = prev.dimensions();
    let (ow, oh) = (
        w.checked_sub(dx.unsigned_abs().try_into().ok()?)?,
        h.checked_sub(dy.unsigned_abs().try_into().ok()?)?,
    );
    if ow < 5 || oh < 5 {
        return None;
    }
    let (a, b) = (prev.bytes(), curr.bytes());
    let mut error = 0u64;
    let mut weight = 0u64;
    let mut texture = 0;
    let mut matched = 0;
    let mut changed = 0;
    let mut inspected = 0;
    let mut support = 0u64;
    let moving = dx != 0 || dy != 0;
    let (nx, ny) = (samples.min(ow - 3), samples.min(oh - 3));
    let stride = w as usize * 4;
    // Stagger both coordinates within each grid cell. A fixed Y midpoint can
    // sample only the whitespace between baselines across the entire page.
    for j in 0..ny {
        for i in 0..nx {
            let y = dy.max(0) as u32 + (j * (oh - 3) + (i * 43 + j * 17) % (oh - 3)) / ny;
            let cy = (i64::from(y) - dy) as u32;
            let x = dx.max(0) as u32 + (i * (ow - 3) + (j * 37 + i * 13) % (ow - 3)) / nx;
            let cx = (i64::from(x) - dx) as u32;
            if mask.is_some_and(|m| {
                m.is_excluded_for_alignment(x, y, w, h) || m.is_excluded_for_alignment(cx, cy, w, h)
            }) {
                continue;
            }
            let pi = y as usize * stride + x as usize * 4;
            let ci = cy as usize * stride + cx as usize * 4;
            // Either endpoint can be occluded. Physical viewfinder shifts have
            // different screen coordinates and must retain their normal checks.
            if same_view && moving && (stationary(a, b, pi, stride) || stationary(a, b, ci, stride))
            {
                continue;
            }
            let mut diff = 0u32;
            let mut grad = 0;
            for off in [0, 12, stride * 3] {
                for c in 0..3 {
                    diff += u32::from(a[pi + off + c].abs_diff(b[ci + off + c]));
                    grad = grad
                        .max(a[pi + c].abs_diff(a[pi + off + c]))
                        .max(b[ci + c].abs_diff(b[ci + off + c]));
                }
            }
            let edge = (dy != 0 && y.min(cy).min(h - 1 - y.max(cy)) < h / 7)
                || (dx != 0 && x.min(cx).min(w - 1 - x.max(cx)) < w / 7);
            let k = if edge { 1 } else { 4 };
            if !moving {
                inspected += 1;
                changed += u32::from(diff > 9 * 8);
            }
            if grad >= 6 {
                texture += k;
                if diff <= 9 * 8 {
                    matched += k;
                    support |= 1 << ((j * 8 / ny) * 8 + i * 8 / nx);
                }
            } else if diff <= 9 * 3 {
                continue;
            }
            error += u64::from(diff.min(9 * 24)) * k;
            weight += k;
        }
    }
    // A tiny animation is not evidence for a page translation. Conversely,
    // unchanged chrome must not turn a substantial repaint into a duplicate.
    if same_view && ((moving && support.count_ones() < 3) || (!moving && changed * 24 > inspected))
    {
        return None;
    }
    if texture < 12 || matched * 2 < texture || weight == 0 {
        return None;
    }
    Some(error as f32 / (9 * weight) as f32)
}

#[allow(clippy::too_many_arguments)]
pub fn register_2d(
    prev: &Frame,
    prev_pyr: &PyramidFrame,
    curr: &Frame,
    curr_pyr: &PyramidFrame,
    velocity_hint: (i64, i64),
    axis_lock: Option<Axis>,
    mask: Option<&StickyMask>,
    cancel: &AtomicBool,
) -> Result<PanoramicMatch, Error> {
    register(
        prev,
        curr,
        Some((prev_pyr, curr_pyr)),
        Search {
            prior: None,
            animation: None,
            axis: axis_lock,
            auto: axis_lock.is_some(),
            movement: (0, 0),
            velocity: velocity_hint,
        },
        mask,
        cancel,
    )
}

// A physical step has known desktop geometry even on blank or periodic pages.
// Trust it only when the entire shared region agrees, not a sparse SAD tie.
pub(super) fn exact_step(
    prev: &Frame,
    curr: &Frame,
    (dx, dy): (i64, i64),
    cancel: &AtomicBool,
) -> Result<bool, Error> {
    let (w, h) = prev.dimensions();
    if dx.unsigned_abs() >= u64::from(w) || dy.unsigned_abs() >= u64::from(h) {
        return Ok(false);
    }
    let stride = w as usize * 4;
    let shared = (w - dx.unsigned_abs() as u32) as usize * 4;
    let offset = |x: i64, y: i64| y.max(0) as usize * stride + x.max(0) as usize * 4;
    let (mut a, mut b) = (offset(dx, dy), offset(-dx, -dy));
    for _ in 0..h - dy.unsigned_abs() as u32 {
        check(cancel)?;
        if prev.bytes()[a..a + shared] != curr.bytes()[b..b + shared] {
            return Ok(false);
        }
        a += stride;
        b += stride;
    }
    Ok(true)
}

pub(super) fn register(
    prev: &Frame,
    curr: &Frame,
    pyramids: Option<(&PyramidFrame, &PyramidFrame)>,
    search: Search,
    mask: Option<&StickyMask>,
    cancel: &AtomicBool,
) -> Result<PanoramicMatch, Error> {
    check(cancel)?;
    let (w, h) = prev.dimensions();
    if curr.dimensions() != (w, h) || pyramids.is_some_and(|(a, b)| a.w != b.w || a.h != b.h) {
        return Err(Error::Dimensions);
    }
    let (dx, dy) = search.movement;
    if (dx, dy) != (0, 0) && exact_step(prev, curr, (dx, dy), cancel)? {
        return Ok(PanoramicMatch::Offset {
            dx,
            dy,
            mean_error: 0.0,
        });
    }
    if prev.bytes() == curr.bytes() {
        return Ok(PanoramicMatch::Duplicate);
    }
    let known = if (dx, dy) == (0, 0) {
        search.animation
    } else {
        None
    };
    let mut search = search;
    if let Some(e) = carousel::region(
        prev,
        curr,
        (dx, dy),
        mask,
        (dx, dy) != (0, 0),
        known,
        cancel,
    )? {
        // Before the first wheel step there is no axis lock. Fixed rails
        // constrain motion across the article, not scrolling along it.
        if e.between_rails && search.axis.is_none() {
            search.axis = match e.one_sided {
                Some(Axis::Horizontal) => Some(Axis::Vertical),
                _ => Some(Axis::Horizontal),
            };
        } else if e.one_sided.is_none() || search.axis.is_none() || e.one_sided == search.axis {
            return Ok(if (dx, dy) == (0, 0) {
                PanoramicMatch::Duplicate
            } else {
                PanoramicMatch::Offset {
                    dx,
                    dy,
                    mean_error: 0.0,
                }
            });
        }
    }
    let peaks = search::peaks(prev, curr, pyramids, search, cancel)?;
    let mut scores = Vec::new();
    for &(dx, dy) in &peaks {
        check(cancel)?;
        if let Some(err) = fine_sad(prev, curr, dx, dy, mask, 52, search.movement == (0, 0)) {
            scores.push((err, dx, dy));
        }
    }
    scores.sort_by(|a, b| a.0.total_cmp(&b.0));
    if search.movement == (0, 0)
        && search.axis != Some(Axis::Horizontal)
        && scores.first().is_none_or(|s| s.0 > MAX_MEAN_ERROR)
    {
        for side in super::sticky::sidebar::gutters(prev, curr, mask.map_or(0, |m| m.bands.top))
            .into_iter()
            .flatten()
        {
            let Some(dy) = search::body_shift(prev, curr, side, cancel)? else {
                continue;
            };
            if side.partial_shift(prev, curr, dy, cancel)?.is_none() {
                continue;
            }
            let mut body = StickyMask::empty();
            if side.lo == 0 {
                body.bands.left = side.hi;
            } else {
                body.bands.right = w - side.lo;
            }
            if carousel::region(prev, curr, (0, dy), Some(&body), false, None, cancel)?.is_some() {
                return Ok(PanoramicMatch::Offset {
                    dx: 0,
                    dy,
                    mean_error: 0.0,
                });
            }
            if let Some(err) = fine_sad(prev, curr, 0, dy, Some(&body), 52, true) {
                if err <= MAX_MEAN_ERROR {
                    return Ok(PanoramicMatch::Offset {
                        dx: 0,
                        dy,
                        mean_error: err,
                    });
                }
            }
        }
    }
    // Even a low mean can describe only the ticker: its dense texture may
    // outvote sparse page text. Prefer a unique verified page surround.
    if search.movement == (0, 0) && scores.first().is_none_or(|s| s.0 > 0.01) {
        let mut verified = Vec::new();
        for p in peaks.into_iter().filter(|&(x, y)| (x == 0) != (y == 0)) {
            if let Some(e) = carousel::region(prev, curr, p, mask, false, None, cancel)? {
                verified.push((p, e));
            }
        }
        // Historical bounds include padding and may cover neighbouring lines.
        // Use them only to break a tie between independently verified offsets.
        if verified.len() > 1 {
            if search.animation.is_some() {
                let mut outside = Vec::new();
                for (p, _) in verified.drain(..) {
                    if let Some(e) =
                        carousel::region(prev, curr, p, mask, false, search.animation, cancel)?
                    {
                        outside.push((p, e));
                    }
                }
                verified = outside;
            }
            // When the ticker translates coherently, either offset can
            // describe a moving rectangle. Prefer only a clearly broader
            // surround on the same axis. Velocity alone proves nothing.
            verified.sort_by_key(|(_, e)| std::cmp::Reverse(e.lanes));
            if verified.is_empty()
                || verified[1..].iter().any(|(p, e)| {
                    let (best, support) = &verified[0];
                    (p.0 == 0) != (best.0 == 0)
                        || support.lanes < e.lanes + 2
                        || support.cells <= e.cells
                })
            {
                return Ok(PanoramicMatch::Rejected(ApproximateMatch::Ambiguous));
            }
        }
        if let Some(&((dx, dy), _)) = verified.first() {
            if search::local_motion(prev, curr, (dx, dy), search, cancel)? {
                return Ok(PanoramicMatch::Rejected(ApproximateMatch::Ambiguous));
            }
            return Ok(PanoramicMatch::Offset {
                dx,
                dy,
                mean_error: 0.0,
            });
        }
    }
    let Some(&(err, dx, dy)) = scores.first() else {
        return Ok(PanoramicMatch::Rejected(ApproximateMatch::NoOverlap));
    };
    if err > MAX_MEAN_ERROR {
        return Ok(PanoramicMatch::Rejected(ApproximateMatch::NoOverlap));
    }
    if scores
        .iter()
        .skip(1)
        .any(|&(v, x, y)| (x, y) != (dx, dy) && v <= (err * UNIQUENESS_RATIO).max(0.01))
    {
        return Ok(PanoramicMatch::Rejected(ApproximateMatch::Ambiguous));
    }
    if (dx, dy) == (0, 0) {
        return Ok(PanoramicMatch::Duplicate);
    }
    if search::local_motion(prev, curr, (dx, dy), search, cancel)? {
        return Ok(PanoramicMatch::Rejected(ApproximateMatch::Ambiguous));
    }
    Ok(PanoramicMatch::Offset {
        dx,
        dy,
        mean_error: err,
    })
}

/// Revisit only the largest non-adjacent overlap. Verify a sparse shortlist
/// densely; even a zero-error anchor must be unique.
pub fn local_anchor_resnap(
    frames: &[SpatialFrame],
    curr: &Frame,
    pred_xy: (i64, i64),
    mask: Option<&StickyMask>,
    cancel: &AtomicBool,
) -> Result<Option<(i64, i64)>, Error> {
    check(cancel)?;
    let (w, h) = curr.dimensions();
    let anchor = frames
        .iter()
        .take(frames.len().saturating_sub(2))
        .filter_map(|f| {
            if f.frame.dimensions() != (w, h) {
                return None;
            }
            let area = u64::from(w).saturating_sub(f.x.abs_diff(pred_xy.0))
                * u64::from(h).saturating_sub(f.y.abs_diff(pred_xy.1));
            (area * 10 >= u64::from(w) * u64::from(h) * 3).then_some((area, f))
        })
        .max_by_key(|item| item.0);
    let Some((_, anchor)) = anchor else {
        return Ok(None);
    };
    let reference = match anchor.frame.contiguous(cancel) {
        Ok(frame) => frame,
        Err(Error::Budget) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut candidates = Vec::new();
    for oy in -12..=12 {
        check(cancel)?;
        for ox in -12..=12 {
            let (dx, dy) = (pred_xy.0 - anchor.x + ox, pred_xy.1 - anchor.y + oy);
            if let Some(err) = fine_sad(&reference, curr, dx, dy, mask, 10, true) {
                candidates.push((err, dx, dy));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best = (f32::MAX, 0, 0);
    let mut second = f32::MAX;
    for (_, x, y) in candidates.into_iter().take(5) {
        if let Some(err) = fine_sad(&reference, curr, x, y, mask, 52, true) {
            if err < best.0 {
                second = best.0;
                best = (err, x, y);
            } else {
                second = second.min(err);
            }
        }
    }
    Ok(
        (best.0 <= MAX_MEAN_ERROR && second > (best.0 * UNIQUENESS_RATIO).max(0.01))
            .then(|| (anchor.x + best.1, anchor.y + best.2)),
    )
}
