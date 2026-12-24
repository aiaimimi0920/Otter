//! Stage 1 of container-aware UI simplification:
//! Detect continuous 1–2 px structural hairlines (borders, splitters, table row rules)
//! and sample authentic local outer-ring container backgrounds for each foreground element.
use crate::{
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Rgb},
};

const RING_PAD: usize = 4;
const DIVIDER_MAX_THICKNESS: usize = 2;
const DIVIDER_EDGE_DIFF: u16 = 28;
const DIVIDER_UNIFORM_DIFF: u16 = 22;
const DIVIDER_MIN_RUN: usize = 24;

// The antialiased last row of a glyph like 置 can span a full 24 px. Look for
// a blend below solid ink with both stems and gaps immediately above it.
fn glyph_foot(sample: &impl Fn(usize, usize) -> Rgb, y: usize, start: usize, end: usize) -> bool {
    if y < 2 || end - start > 32 {
        return false;
    }
    let (mut stem, mut gap) = (false, false);
    for x in start..end {
        let solid = sample(x, y - 1);
        let ink = color::lightness(solid);
        let fringe = color::lightness(sample(x, y));
        let paper = color::lightness(sample(x, y + 1));
        if ink.abs_diff(paper) <= 80
            || ink.abs_diff(fringe) > 32
            || !(ink.min(paper)..=ink.max(paper)).contains(&fringe)
        {
            return false;
        }
        let delta = color::ink_distance(sample(x, y - 2), solid);
        stem |= delta < DIVIDER_EDGE_DIFF;
        gap |= delta > 280;
    }
    stem && gap
}

/// Build a boolean mask aligned to `region` marking 1–2 px continuous horizontal/vertical hairlines.
pub(crate) fn detect_dividers(source: &[u8], size: (usize, usize), region: PixelRect) -> Vec<bool> {
    let w = region.width;
    let h = region.height;
    let mut mask = vec![false; w * h];
    let img_w = size.0;

    let sample =
        |lx: usize, ly: usize| -> Rgb { color::read(source, img_w, region.x + lx, region.y + ly) };

    // Horizontal hairlines (1–2 px tall with high perpendicular contrast and low parallel variance).
    let min_h_run = DIVIDER_MIN_RUN.min((w * 35) / 100).max(8);
    if h >= 3 {
        let mut y = 1;
        while y + 1 < h {
            let mut x = 0;
            while x < w {
                let c = sample(x, y);
                let above = sample(x, y - 1);
                let below = sample(x, y + 1);
                let is_1px = color::ink_distance(c, above) >= DIVIDER_EDGE_DIFF
                    && color::ink_distance(c, below) >= DIVIDER_EDGE_DIFF;
                let is_2px = !is_1px
                    && y + 2 < h
                    && color::ink_distance(c, sample(x, y + 1)) <= DIVIDER_UNIFORM_DIFF
                    && color::ink_distance(c, above) >= DIVIDER_EDGE_DIFF
                    && color::ink_distance(sample(x, y + 1), sample(x, y + 2)) >= DIVIDER_EDGE_DIFF;
                if is_1px || is_2px {
                    let thick = if is_2px { DIVIDER_MAX_THICKNESS } else { 1 };
                    let start = x;
                    let ref_c = c;
                    let mut end = x + 1;
                    while end < w {
                        let cur = sample(end, y);
                        if color::ink_distance(cur, ref_c) > DIVIDER_UNIFORM_DIFF {
                            break;
                        }
                        let top_ok =
                            color::ink_distance(cur, sample(end, y - 1)) >= DIVIDER_EDGE_DIFF;
                        let bot_y = (y + thick).min(h - 1);
                        let bot_ok =
                            color::ink_distance(sample(end, y + thick - 1), sample(end, bot_y))
                                >= DIVIDER_EDGE_DIFF;
                        if !top_ok || !bot_ok {
                            break;
                        }
                        end += 1;
                    }
                    if end - start >= min_h_run && !(is_1px && glyph_foot(&sample, y, start, end)) {
                        for dy in 0..thick {
                            let row = (y + dy) * w;
                            for dx in start..end {
                                mask[row + dx] = true;
                            }
                        }
                    }
                    x = end;
                } else {
                    x += 1;
                }
            }
            y += 1;
        }
    }

    // Vertical hairlines (1–2 px wide).
    let min_v_run = DIVIDER_MIN_RUN.min((h * 35) / 100).max(8);
    if w >= 3 {
        let mut x = 1;
        while x + 1 < w {
            let mut y = 0;
            while y < h {
                let c = sample(x, y);
                let left = sample(x - 1, y);
                let right = sample(x + 1, y);
                let is_1px = color::ink_distance(c, left) >= DIVIDER_EDGE_DIFF
                    && color::ink_distance(c, right) >= DIVIDER_EDGE_DIFF;
                let is_2px = !is_1px
                    && x + 2 < w
                    && color::ink_distance(c, sample(x + 1, y)) <= DIVIDER_UNIFORM_DIFF
                    && color::ink_distance(c, left) >= DIVIDER_EDGE_DIFF
                    && color::ink_distance(sample(x + 1, y), sample(x + 2, y)) >= DIVIDER_EDGE_DIFF;
                if is_1px || is_2px {
                    let thick = if is_2px { DIVIDER_MAX_THICKNESS } else { 1 };
                    let start = y;
                    let ref_c = c;
                    let mut end = y + 1;
                    while end < h {
                        let cur = sample(x, end);
                        if color::ink_distance(cur, ref_c) > DIVIDER_UNIFORM_DIFF {
                            break;
                        }
                        let l_ok =
                            color::ink_distance(cur, sample(x - 1, end)) >= DIVIDER_EDGE_DIFF;
                        let rx = (x + thick).min(w - 1);
                        let r_ok = color::ink_distance(sample(x + thick - 1, end), sample(rx, end))
                            >= DIVIDER_EDGE_DIFF;
                        if !l_ok || !r_ok {
                            break;
                        }
                        end += 1;
                    }
                    if end - start >= min_v_run {
                        for dy in start..end {
                            let row = dy * w;
                            for dx in 0..thick {
                                mask[row + x + dx] = true;
                            }
                        }
                    }
                    y = end;
                } else {
                    y += 1;
                }
            }
            x += 1;
        }
    }

    mask
}

/// Sample authentic outer-ring container background RGB around `item` (in global image coordinates),
/// ignoring structural hairline pixels inside `divider_mask`.
pub(crate) fn sample_local_container_bg(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
    item: PixelRect,
) -> Rgb {
    let outer = item.padded(RING_PAD, size);
    let mut rs = Vec::with_capacity(64);
    let mut gs = Vec::with_capacity(64);
    let mut bs = Vec::with_capacity(64);

    let mut push = |gx: usize, gy: usize| {
        if gx >= region.x && gx < region.right() && gy >= region.y && gy < region.bottom() {
            let idx = (gy - region.y) * region.width + (gx - region.x);
            if divider_mask[idx] {
                return;
            }
        }
        let rgb = color::read(source, size.0, gx, gy);
        rs.push(rgb[0]);
        gs.push(rgb[1]);
        bs.push(rgb[2]);
    };

    // Sample top/bottom ring rows and left/right ring columns with stride capping for huge items.
    let step_x = (outer.width / 48).max(1);
    let step_y = (outer.height / 48).max(1);
    for gy in outer.y..item.y {
        let mut gx = outer.x;
        while gx < outer.right() {
            push(gx, gy);
            gx += step_x;
        }
    }
    for gy in item.bottom()..outer.bottom() {
        let mut gx = outer.x;
        while gx < outer.right() {
            push(gx, gy);
            gx += step_x;
        }
    }
    for gx in outer.x..item.x {
        let mut gy = item.y;
        while gy < item.bottom() {
            push(gx, gy);
            gy += step_y;
        }
    }
    for gx in item.right()..outer.right() {
        let mut gy = item.y;
        while gy < item.bottom() {
            push(gx, gy);
            gy += step_y;
        }
    }

    if rs.is_empty() {
        // Fallback: corner pixels of `item`.
        return color::read(source, size.0, item.x, item.y);
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}
