//! Move an axial cut off a repainted stroke onto the nearest verified quiet
//! line. Limit the replacement to the leading edge of a monotone sweep.
use super::{check, AtomicBool, Error, SpatialFrame};

#[derive(Clone, Copy)]
pub(super) struct Cut {
    vertical: bool,
    start: u32,
    end: u32,
}
impl Cut {
    pub fn vertical(self) -> bool {
        self.vertical
    }
    pub fn contains(self, x: u32, y: u32) -> bool {
        (self.start..self.end).contains(&if self.vertical { y } else { x })
    }
}

pub(super) fn cuts(
    frames: &[SpatialFrame],
    cancel: &AtomicBool,
) -> Result<Vec<Option<Cut>>, Error> {
    let mut cuts = vec![None; frames.len()];
    let mut direction = None;
    'pair: for (i, pair) in frames.windows(2).enumerate() {
        check(cancel)?;
        let (a, b) = (&pair[0], &pair[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let sign = (dx.signum(), dy.signum());
        if (dx == 0) == (dy == 0)
            || direction.is_some_and(|d| d != sign)
            || a.frame.dimensions() != b.frame.dimensions()
        {
            break;
        }
        direction = Some(sign);
        let vertical = dx == 0;
        let delta = if vertical { dy } else { dx };
        let (w, h) = a.frame.dimensions();
        let (extent, cross) = if vertical { (h, w) } else { (w, h) };
        if delta.unsigned_abs() + 6 >= u64::from(extent) || cross < 8 {
            continue;
        }
        let overlap = extent - delta.unsigned_abs() as u32;
        let mut changed = false;
        let mut detailed = false;
        let mut quiet = 0;
        for distance in 1..=overlap.min(24) {
            let q = if delta > 0 {
                overlap - distance
            } else {
                extent - overlap + distance - 1
            };
            let p = (i64::from(q) + delta) as u32;
            let read = |f: &crate::long_capture::Frame, line: u32, t: u32| -> [u8; 3] {
                let (x, y) = if vertical { (t, line) } else { (line, t) };
                f.run(x, y)[..3].try_into().unwrap()
            };
            let mut gradient = 0;
            let mut residual = 0;
            for t in (0..cross - 1).step_by(cross.div_ceil(512) as usize) {
                let old = read(&a.frame, p, t);
                let new = read(&b.frame, q, t);
                let neighbor = read(&b.frame, q, t + 1);
                for c in 0..3 {
                    gradient = gradient.max(new[c].abs_diff(neighbor[c]));
                    residual = residual.max(old[c].abs_diff(new[c]));
                }
                if residual > 12 {
                    break;
                }
            }
            if residual > 12 {
                break;
            }
            changed |= residual != 0;
            detailed |= gradient >= 24;
            quiet = if gradient < 6 && residual <= 4 {
                quiet + 1
            } else {
                0
            };
            if distance >= 4 {
                if !changed || !detailed {
                    break;
                }
                if quiet >= 2 {
                    // Sparse sampling can propose a cut, never authorize it.
                    // Check both quiet lines and every pixel to be replaced.
                    for back in 0..distance {
                        check(cancel)?;
                        let r = if delta > 0 { q + back } else { q - back };
                        let s = (i64::from(r) + delta) as u32;
                        let mut prev = read(&b.frame, r, 0);
                        for t in 0..cross {
                            let old = read(&a.frame, s, t);
                            let new = read(&b.frame, r, t);
                            if (0..3).any(|c| {
                                old[c].abs_diff(new[c]) > if back < 2 { 4 } else { 12 }
                                    || (back < 2 && prev[c].abs_diff(new[c]) >= 6)
                            }) {
                                continue 'pair;
                            }
                            prev = new;
                        }
                    }
                    let start = if delta > 0 { q } else { extent - overlap };
                    cuts[i + 1] = Some(Cut {
                        vertical,
                        start,
                        end: start + distance,
                    });
                    break;
                }
            }
        }
    }
    Ok(cuts)
}
