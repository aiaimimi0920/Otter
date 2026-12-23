//! Smart tolerance temporal stability detector for translucent/shadowed/blinking sticky
//! edge bands (top, bottom, left, right) and floating corner/side pills & FABs.
use super::{Error, Frame};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
#[path = "long_capture_sticky_chrome.rs"]
pub(super) mod chrome;
#[path = "long_capture_sticky_floating.rs"]
pub(super) mod floating;
#[path = "long_capture_sticky_rail.rs"]
pub(super) mod rail;
#[path = "long_capture_sticky_sidebar.rs"]
pub(super) mod sidebar;

pub const BLOCK_SIZE: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StickyConfig {
    pub enabled: bool,
    pub shadow_margin_px: u32,
    pub max_fab_area_ratio: f32,
}

impl Default for StickyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            shadow_margin_px: 4,
            max_fab_area_ratio: 0.06,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StickyBands {
    pub top: u32,
    pub bottom: u32,
    pub left: u32,
    pub right: u32,
}

impl StickyBands {
    const EMPTY: Self = Self {
        top: 0,
        bottom: 0,
        left: 0,
        right: 0,
    };

    pub fn is_empty(self) -> bool {
        self.top == 0 && self.bottom == 0 && self.left == 0 && self.right == 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StickyMask {
    pub bands: StickyBands,
    pub(super) chrome: StickyBands,
    pub grid_w: u32,
    pub grid_h: u32,
    fab_blocks: Vec<u8>,
    prior_views: Vec<Arc<Self>>,
    pub(super) floating: Vec<Option<Arc<floating::Mask>>>,
    pub(super) rails: Vec<Option<rail::Rail>>,
    pub(super) sidebars: Vec<Option<sidebar::Sidebar>>,
}

impl StickyMask {
    pub const fn empty() -> Self {
        Self {
            chrome: StickyBands::EMPTY,
            bands: StickyBands::EMPTY,
            grid_w: 0,
            grid_h: 0,
            fab_blocks: Vec::new(),
            prior_views: Vec::new(),
            floating: Vec::new(),
            rails: Vec::new(),
            sidebars: Vec::new(),
        }
    }

    pub fn has_any(&self) -> bool {
        !self.floating.is_empty()
            || !self.sidebars.is_empty()
            || !self.rails.is_empty()
            || !self.bands.is_empty()
            || self.has_fab()
            || self
                .prior_views
                .iter()
                .any(|m| !m.bands.is_empty() || m.has_fab())
    }

    // Alignment uses the current viewport only. Store a shared, history-free
    // geometry for each retired view so export never reinterprets old frames.
    pub(super) fn replace_geometry(&mut self, mut next: Self, view_end: Option<usize>) {
        next.rails = std::mem::take(&mut self.rails);
        next.sidebars = std::mem::take(&mut self.sidebars);
        next.floating = std::mem::take(&mut self.floating);
        next.prior_views = std::mem::take(&mut self.prior_views);
        if let Some(end) = view_end {
            next.prior_views.resize(end, Arc::new(std::mem::take(self)));
        }
        *self = next;
    }

    pub(super) fn geometry(&self, frame: usize) -> &Self {
        self.prior_views.get(frame).map_or(self, Arc::as_ref)
    }

    pub fn has_fab(&self) -> bool {
        self.fab_blocks.iter().any(|&v| v != 0)
    }

    pub fn is_fab_pixel(&self, x: u32, y: u32) -> bool {
        if self.grid_w == 0 || self.grid_h == 0 || self.fab_blocks.is_empty() {
            return false;
        }
        let bx = (x / BLOCK_SIZE).min(self.grid_w - 1);
        let by = (y / BLOCK_SIZE).min(self.grid_h - 1);
        self.fab_blocks[(by * self.grid_w + bx) as usize] != 0
    }

    pub fn is_excluded_for_alignment(&self, x: u32, y: u32, w: u32, h: u32) -> bool {
        if y < self.bands.top
            || y >= h.saturating_sub(self.bands.bottom)
            || x < self.bands.left
            || x >= w.saturating_sub(self.bands.right)
        {
            return true;
        }
        self.is_fab_pixel(x, y)
            || self
                .rails
                .last()
                .copied()
                .flatten()
                .is_some_and(|r| r.background(x, y).is_some())
    }
}

#[derive(Clone, Copy, Default)]
struct BlockStat {
    luma: f32,
    r: f32,
    g: f32,
    b: f32,
    grad: f32,
}

fn compute_grid(
    frame: &Frame,
    gw: u32,
    gh: u32,
    cancel: &AtomicBool,
) -> Result<Vec<BlockStat>, Error> {
    let (w, h) = frame.dimensions();
    let bytes = frame.bytes();
    let mut stats = vec![BlockStat::default(); (gw * gh) as usize];
    for by in 0..gh {
        check(cancel)?;
        let y0 = by * BLOCK_SIZE;
        let y1 = (y0 + BLOCK_SIZE).min(h);
        for bx in 0..gw {
            let x0 = bx * BLOCK_SIZE;
            let x1 = (x0 + BLOCK_SIZE).min(w);
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_grad = 0.0f32;
            let mut n = 0.0f32;
            for y in (y0..y1).step_by(2) {
                let row = y as usize * w as usize * 4;
                for x in (x0..x1).step_by(2) {
                    let i = row + x as usize * 4;
                    let (b, g, r) = (bytes[i] as f32, bytes[i + 1] as f32, bytes[i + 2] as f32);
                    let l = 0.114 * b + 0.587 * g + 0.299 * r;
                    sum_b += b;
                    sum_g += g;
                    sum_r += r;
                    sum_l += l;
                    if x + 1 < x1 {
                        let ni = i + 4;
                        let nl = 0.114 * bytes[ni] as f32
                            + 0.587 * bytes[ni + 1] as f32
                            + 0.299 * bytes[ni + 2] as f32;
                        sum_grad += (nl - l).abs();
                    }
                    if y + 1 < y1 {
                        let ni = i + w as usize * 4;
                        let nl = 0.114 * bytes[ni] as f32
                            + 0.587 * bytes[ni + 1] as f32
                            + 0.299 * bytes[ni + 2] as f32;
                        sum_grad += (nl - l).abs();
                    }
                    n += 1.0;
                }
            }
            let inv = if n > 0.0 { 1.0 / n } else { 0.0 };
            stats[(by * gw + bx) as usize] = BlockStat {
                luma: sum_l * inv,
                r: sum_r * inv,
                g: sum_g * inv,
                b: sum_b * inv,
                grad: sum_grad * inv,
            };
        }
    }
    Ok(stats)
}

#[inline]
fn block_delta(a: BlockStat, b: BlockStat) -> f32 {
    let dr = (a.r - b.r).abs();
    let dg = (a.g - b.g).abs();
    let db = (a.b - b.b).abs();
    let dl = (a.luma - b.luma).abs();
    (dr + dg + db) * 0.28 + dl * 0.16
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Analyze `>= 3` frames with motion deltas `(dx, dy)` between consecutive frames to detect:
/// 1. Contiguous Top / Bottom / Left / Right sticky bands (tolerant to translucent
///    `backdrop-filter` bleed and blinking cursors), expanded inward by `+shadow_margin_px`.
/// 2. Small edge-adjacent floating pills & FABs (`<= max_fab_area_ratio` of viewport).
pub fn analyze_temporal_stability(
    frames: &[&Frame],
    motions: &[(i64, i64)],
    cfg: StickyConfig,
    cancel: &AtomicBool,
) -> Result<StickyMask, Error> {
    check(cancel)?;
    if !cfg.enabled || frames.len() < 3 || motions.len() + 1 < frames.len() {
        return Ok(StickyMask::empty());
    }
    let (w, h) = frames[0].dimensions();
    if w < BLOCK_SIZE * 2 || h < BLOCK_SIZE * 2 {
        return Ok(StickyMask::empty());
    }
    if frames.iter().any(|f| f.dimensions() != (w, h)) {
        return Ok(StickyMask::empty());
    }
    let moving_pairs = motions
        .iter()
        .filter(|&&(dx, dy)| dx != 0 || dy != 0)
        .count();
    if moving_pairs < 2 {
        return Ok(StickyMask::empty());
    }
    let gw = w.div_ceil(BLOCK_SIZE);
    let gh = h.div_ceil(BLOCK_SIZE);
    let cell_count = (gw * gh) as usize;
    if motions
        .iter()
        .any(|&(dx, dy)| dx.unsigned_abs() >= u64::from(w) || dy.unsigned_abs() >= u64::from(h))
    {
        return Err(Error::Dimensions);
    }
    let bytes = cell_count
        .checked_mul(frames.len())
        .and_then(|n| n.checked_mul(std::mem::size_of::<BlockStat>()))
        .ok_or(Error::Budget)?;
    let _lease = crate::pixels::reserve(bytes).ok_or(Error::Budget)?;
    let grids: Vec<Vec<BlockStat>> = frames
        .iter()
        .map(|f| compute_grid(f, gw, gh, cancel))
        .collect::<Result<_, _>>()?;
    check(cancel)?;

    let mut stable = vec![0u8; cell_count];
    let mut deltas = Vec::with_capacity(frames.len());
    for by in 0..gh {
        check(cancel)?;
        for bx in 0..gw {
            let idx = (by * gw + bx) as usize;
            deltas.clear();
            let mut moved_deltas = 0usize;
            let mut pair_count = 0usize;
            let mut grad_ok = 0usize;
            let ref_g = grids[0][idx];
            for fi in 1..frames.len() {
                let (dx, dy) = motions[fi - 1];
                if dx == 0 && dy == 0 {
                    continue;
                }
                pair_count += 1;
                let cur_g = grids[fi][idx];
                let d_stat = block_delta(ref_g, cur_g);
                deltas.push(d_stat);
                if (cur_g.grad - ref_g.grad).abs() <= (ref_g.grad.max(cur_g.grad) * 0.45 + 6.0) {
                    grad_ok += 1;
                }
                // Compare screen-fixed and world-aligned pixels. Block means
                // alone also stay stable on white margins and noisy canvases.
                let (a, b) = (frames[fi - 1].bytes(), frames[fi].bytes());
                let mut fixed = 0u32;
                let mut shifted = 0u32;
                let mut count = 0;
                for y in (by * BLOCK_SIZE..((by + 1) * BLOCK_SIZE).min(h)).step_by(3) {
                    for x in (bx * BLOCK_SIZE..((bx + 1) * BLOCK_SIZE).min(w)).step_by(3) {
                        let i = ((y * w + x) * 4) as usize;
                        let delta = |a: &[u8], b: &[u8]| {
                            u32::from(a[0].abs_diff(b[0]))
                                + u32::from(a[1].abs_diff(b[1]))
                                + u32::from(a[2].abs_diff(b[2]))
                        };
                        let mut world = 0;
                        for sign in [-1, 1] {
                            let tx = i64::from(x) + dx * sign;
                            let ty = i64::from(y) + dy * sign;
                            if (0..i64::from(w)).contains(&tx) && (0..i64::from(h)).contains(&ty) {
                                let j = ((ty * i64::from(w) + tx) * 4) as usize;
                                world = world.max(if sign > 0 {
                                    delta(&a[j..], &b[i..])
                                } else {
                                    delta(&a[i..], &b[j..])
                                });
                            }
                        }
                        fixed += delta(&a[i..], &b[i..]);
                        shifted += world;
                        count += 1;
                    }
                }
                if shifted > count * 12 && shifted > fixed + count * 6 {
                    moved_deltas += 1;
                }
            }
            if pair_count == 0 {
                continue;
            }
            deltas.sort_by(|a, b| a.total_cmp(b));
            let median_d = deltas[deltas.len() / 2];
            // Tolerate ~20% translucent backdrop bleed (delta up to ~28) when local gradient
            // structure stays correlated across frames and content genuinely scrolled beneath.
            let is_solid_stable = median_d <= 6.0;
            let is_translucent_stable = median_d <= 32.0
                && grad_ok * 2 >= pair_count
                && (ref_g.grad >= 0.4 || moved_deltas > 0);
            if (is_solid_stable || is_translucent_stable) && moved_deltas * 2 >= pair_count {
                // A moving article next to a FAB can also disagree with the
                // predicted frame. Only screen-fixed blocks seed FAB halos.
                stable[idx] = if is_solid_stable { 2 } else { 1 };
            }
        }
    }

    let row_frac = |y: u32| -> f32 {
        let mut s = 0u32;
        for x in 0..gw {
            s += u32::from(stable[(y * gw + x) as usize] != 0);
        }
        s as f32 / gw as f32
    };
    let col_frac = |x: u32| -> f32 {
        let mut s = 0u32;
        for y in 0..gh {
            s += u32::from(stable[(y * gw + x) as usize] != 0);
        }
        s as f32 / gh as f32
    };
    let max_h_blocks = (gh as f32 * 0.35).floor() as u32;
    let max_w_blocks = (gw as f32 * 0.35).floor() as u32;
    let mut top_b = 0u32;
    while top_b < max_h_blocks && row_frac(top_b) >= 0.70 {
        top_b += 1;
    }
    let mut bot_b = 0u32;
    while bot_b < max_h_blocks && top_b + bot_b < gh && row_frac(gh - 1 - bot_b) >= 0.70 {
        bot_b += 1;
    }
    let mut left_b = 0u32;
    while left_b < max_w_blocks && col_frac(left_b) >= 0.70 {
        left_b += 1;
    }
    let mut right_b = 0u32;
    while right_b < max_w_blocks && left_b + right_b < gw && col_frac(gw - 1 - right_b) >= 0.70 {
        right_b += 1;
    }

    let margin = cfg.shadow_margin_px;
    let bands = StickyBands {
        top: if top_b > 0 {
            (top_b * BLOCK_SIZE + margin).min(h / 2)
        } else {
            0
        },
        bottom: if bot_b > 0 {
            (bot_b * BLOCK_SIZE + margin).min(h / 2)
        } else {
            0
        },
        left: if left_b > 0 {
            (left_b * BLOCK_SIZE + margin).min(w / 2)
        } else {
            0
        },
        right: if right_b > 0 {
            (right_b * BLOCK_SIZE + margin).min(w / 2)
        } else {
            0
        },
    };

    // Detect small edge-adjacent floating pills / FABs outside the detected sticky edge bands.
    let mut fab_blocks = vec![0u8; cell_count];
    let mut visited = vec![0u8; cell_count];
    let max_fab_blocks = ((cell_count as f32) * cfg.max_fab_area_ratio.clamp(0.01, 0.25))
        .ceil()
        .max(1.0) as usize;
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();
    let in_band = |bx: u32, by: u32| -> bool {
        by < top_b
            || by >= gh.saturating_sub(bot_b)
            || bx < left_b
            || bx >= gw.saturating_sub(right_b)
    };
    for by in 0..gh {
        for bx in 0..gw {
            let start = (by * gw + bx) as usize;
            if stable[start] != 2 || visited[start] != 0 || in_band(bx, by) {
                continue;
            }
            comp.clear();
            queue.clear();
            visited[start] = 1;
            queue.push_back((bx, by));
            let mut near_edge = false;
            while let Some((cx, cy)) = queue.pop_front() {
                comp.push((cx, cy));
                let dist_edge = cx
                    .min(cy)
                    .min(gw.saturating_sub(1 + cx))
                    .min(gh.saturating_sub(1 + cy));
                let dist_band = cy
                    .saturating_sub(top_b)
                    .min(gh.saturating_sub(bot_b + 1 + cy))
                    .min(cx.saturating_sub(left_b))
                    .min(gw.saturating_sub(right_b + 1 + cx));
                if dist_edge <= 4 || dist_band <= 4 {
                    near_edge = true;
                }
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx >= gw || ny >= gh || in_band(nx, ny) {
                        continue;
                    }
                    let ni = (ny * gw + nx) as usize;
                    if stable[ni] == 2 && visited[ni] == 0 {
                        visited[ni] = 1;
                        queue.push_back((nx, ny));
                    }
                }
            }
            if near_edge && !comp.is_empty() && comp.len() <= max_fab_blocks {
                // Keep components that either have interior edge contrast OR are surrounded by moving body blocks.
                let max_grad = comp
                    .iter()
                    .map(|&(cx, cy)| grids[0][(cy * gw + cx) as usize].grad)
                    .fold(0.0f32, f32::max);
                let mut border_contrast = false;
                for &(cx, cy) in &comp {
                    let g0 = grids[0][(cy * gw + cx) as usize];
                    for (nx, ny) in [
                        (cx.wrapping_sub(1), cy),
                        (cx + 1, cy),
                        (cx, cy.wrapping_sub(1)),
                        (cx, cy + 1),
                    ] {
                        if nx < gw && ny < gh && stable[(ny * gw + nx) as usize] != 2 {
                            if block_delta(g0, grids[0][(ny * gw + nx) as usize]) >= 12.0 {
                                border_contrast = true;
                                break;
                            }
                        }
                    }
                    if border_contrast {
                        break;
                    }
                }
                if max_grad >= 1.5 || border_contrast {
                    for &(cx, cy) in &comp {
                        // Mark block + immediate 1-block halo to catch AA/drop-shadow edges cleanly.
                        for dy in -1i32..=1 {
                            for dx in -1i32..=1 {
                                let hx = cx as i32 + dx;
                                let hy = cy as i32 + dy;
                                if hx >= 0 && hy >= 0 && hx < gw as i32 && hy < gh as i32 {
                                    if !in_band(hx as u32, hy as u32) {
                                        fab_blocks[(hy as u32 * gw + hx as u32) as usize] = 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(StickyMask {
        bands,
        chrome: StickyBands::default(),
        grid_w: gw,
        grid_h: gh,
        fab_blocks,
        prior_views: Vec::new(),
        floating: Vec::new(),
        rails: Vec::new(),
        sidebars: Vec::new(),
    })
}

#[cfg(test)]
#[path = "long_capture_sticky_tests.rs"]
mod tests;
