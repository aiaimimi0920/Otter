//! Stage 1 of container-aware UI simplification:
//! Detect continuous 1–2 px structural hairlines (borders, splitters, table row rules)
//! and sample authentic local outer-ring container backgrounds for each foreground element.
use super::containers::Median;
use crate::{
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Rgb},
};

const RING_PAD: usize = 4;
const DIVIDER_MAX_THICKNESS: usize = 2;
const DIVIDER_EDGE_DIFF: u16 = 28;
const DIVIDER_UNIFORM_DIFF: u16 = 22;
const DIVIDER_MIN_RUN: usize = 24;

// An antialiased fringe of a thick stroke is uniform along its length, but
// separates solid ink from paper instead of having paper on both sides.
fn stroke_edge(len: usize, sides: impl Fn(usize) -> (Rgb, Rgb, Rgb, Rgb)) -> bool {
    if len > 32 {
        return false;
    }
    let mut contrast = 0;
    let mut returns = 0;
    for i in 0..len {
        let (left, a, b, right) = sides(i);
        if color::ink_distance(a, b) > 280 {
            contrast += 1;
            // A real divider between different panels never returns to paper.
            if color::ink_distance(left, right) < 56
                || color::ink_distance(left, b) < 56
                || color::ink_distance(right, a) < 56
            {
                returns += 1;
            }
        }
    }
    contrast * 5 >= len * 4 && returns * 5 >= len
}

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
    // Equal premultiplied pixels cannot start a rule. Compare all four bytes
    // before unpremultiplying; different encodings still use the RGB test.
    let same = |x: usize, y: usize, delta: usize| {
        let i = ((region.y + y) * img_w + region.x + x) * 4;
        let j = i - delta * 4;
        source[i..i + 4] == source[j..j + 4]
    };

    // Horizontal hairlines (1–2 px tall with high perpendicular contrast and low parallel variance).
    let min_h_run = DIVIDER_MIN_RUN.min((w * 35) / 100).max(8);
    if h >= 3 {
        let mut y = 1;
        while y + 1 < h {
            let mut x = 0;
            while x < w {
                if same(x, y, img_w) {
                    x += 1;
                    continue;
                }
                let c = sample(x, y);
                let above = sample(x, y - 1);
                if color::ink_distance(c, above) < DIVIDER_EDGE_DIFF {
                    x += 1;
                    continue;
                }
                let below = sample(x, y + 1);
                let delta = color::ink_distance(c, below);
                let is_1px = delta >= DIVIDER_EDGE_DIFF;
                let is_2px = delta <= DIVIDER_UNIFORM_DIFF
                    && y + 2 < h
                    && color::ink_distance(below, sample(x, y + 2)) >= DIVIDER_EDGE_DIFF;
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
                        if !top_ok
                            || !bot_ok
                            || (is_2px
                                && color::ink_distance(sample(end, y + 1), ref_c)
                                    > DIVIDER_UNIFORM_DIFF)
                        {
                            break;
                        }
                        end += 1;
                    }
                    if end - start >= min_h_run
                        && !(is_1px && glyph_foot(&sample, y, start, end))
                        && !stroke_edge(end - start, |i| {
                            (
                                sample(start + i, y.saturating_sub(5)),
                                sample(start + i, y - 1),
                                sample(start + i, y + thick),
                                sample(start + i, (y + thick + 4).min(h - 1)),
                            )
                        })
                    {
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
                if same(x, y, 1) {
                    y += 1;
                    continue;
                }
                let c = sample(x, y);
                let left = sample(x - 1, y);
                if color::ink_distance(c, left) < DIVIDER_EDGE_DIFF {
                    y += 1;
                    continue;
                }
                let right = sample(x + 1, y);
                let delta = color::ink_distance(c, right);
                let is_1px = delta >= DIVIDER_EDGE_DIFF;
                let is_2px = delta <= DIVIDER_UNIFORM_DIFF
                    && x + 2 < w
                    && color::ink_distance(right, sample(x + 2, y)) >= DIVIDER_EDGE_DIFF;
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
                        if !l_ok
                            || !r_ok
                            || (is_2px
                                && color::ink_distance(sample(x + 1, end), ref_c)
                                    > DIVIDER_UNIFORM_DIFF)
                        {
                            break;
                        }
                        end += 1;
                    }
                    if end - start >= min_v_run
                        && !stroke_edge(end - start, |i| {
                            (
                                sample(x.saturating_sub(5), start + i),
                                sample(x - 1, start + i),
                                sample(x + thick, start + i),
                                sample((x + thick + 4).min(w - 1), start + i),
                            )
                        })
                    {
                        for dy in start..end {
                            let row = dy * w;
                            for dx in 0..thick {
                                mask[row + x + dx] = true;
                            }
                        }
                        for (vy, sy) in [(start, -1), (end - 1, 1)] {
                            for (vx, sx) in [(x, 1), (x + thick - 1, -1)] {
                                protect_arc(&mut mask, &sample, (w, h), (vx, vy), (sx, sy));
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

// A curved border left between two straight runs otherwise becomes a small
// icon. Follow the ridge one diagonal at a time, committing only after it
// reaches the perpendicular rule. Never protect the whole corner rectangle.
fn protect_arc(
    mask: &mut [bool],
    sample: &impl Fn(usize, usize) -> Rgb,
    (w, h): (usize, usize),
    (x, y): (usize, usize),
    (sx, sy): (isize, isize),
) {
    let max_x = if sx > 0 { w - x - 1 } else { x };
    let max_y = if sy > 0 { h - y - 1 } else { y };
    let col = |u: usize| x.wrapping_add_signed(sx * u as isize);
    let row = |v: usize| y.wrapping_add_signed(sy * v as isize);
    let idx = |u, v| row(v) * w + col(u);
    for dy in (6..=32.min(max_y)).rev() {
        let Some(dx) = (dy - 3..=(dy + 3).min(max_x.saturating_sub(5))).find(|&u| {
            mask[idx(u, dy)] && !mask[idx(u - 1, dy)] && (1..=5).all(|i| mask[idx(u + i, dy)])
        }) else {
            continue;
        };
        let outside = sample(x, row(dy));
        let inside = sample(col(dx), y);
        let threshold = DIVIDER_EDGE_DIFF.max(color::ink_distance(inside, outside) + 8);
        let mut path = [0usize; 68];
        let mut prev = 0usize;
        for t in 1..dx + dy {
            let lo = t.saturating_sub(dy).max(prev.saturating_sub(1));
            let hi = dx.min(t).min(prev + 2);
            let mut peak = 0;
            for u in lo..=hi {
                let d = color::ink_distance(outside, sample(col(u), row(t - u)));
                if d > peak {
                    peak = d;
                    path[t] = u;
                }
            }
            if peak < threshold {
                return;
            }
            prev = path[t];
        }
        let mid = path[(dx + dy) / 2];
        if prev + 2 < dx || mid * 10 < dx || mid * 2 >= dx {
            return;
        }
        for (t, &u) in path.iter().enumerate().take(dx + dy).skip(1) {
            for a in u.saturating_sub(1).max(t.saturating_sub(dy))..=(u + 1).min(t).min(dx) {
                mask[idx(a, t - a)] = true;
            }
        }
        return;
    }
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
    let mut median = Median::new();

    let mut push = |gx: usize, gy: usize| {
        if gx >= region.x && gx < region.right() && gy >= region.y && gy < region.bottom() {
            let idx = (gy - region.y) * region.width + (gx - region.x);
            if divider_mask[idx] {
                return;
            }
        }
        median.add(color::read(source, size.0, gx, gy));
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

    median
        .rgb()
        .unwrap_or_else(|| color::read(source, size.0, item.x, item.y))
}

#[test]
fn two_pixel_rule_stops_where_second_lane_changes_color() {
    let region = PixelRect {
        x: 0,
        y: 0,
        width: 80,
        height: 80,
    };
    for vertical in [false, true] {
        let mut image = vec![255; 80 * 80 * 4];
        let at = |x: usize, y: usize| if vertical { x * 80 + y } else { y * 80 + x };
        for x in 1..79 {
            for y in 10..12 {
                let i = at(x, y) * 4;
                image[i..i + 3].fill(if x == 45 && y == 11 { 140 } else { 20 });
            }
        }
        let mask = detect_dividers(&image, (80, 80), region);
        assert!(mask[at(20, 11)]);
        assert!(!mask[at(45, 11)]);
    }
}

#[test]
fn rounded_frame_stays_intact_but_an_icon_or_disconnected_rules_do_not_become_dividers() {
    use super::{simplify, Pixels, SimplifyPalette, SimplifyScope};
    let region = PixelRect {
        x: 4,
        y: 3,
        width: 160,
        height: 100,
    };
    for (radius, thickness, dark) in [(12usize, 1, false), (20, 2, true), (20, 1, false)] {
        let paper = if dark { 24 } else { 255 };
        let mut image = [paper, paper, paper, 255].repeat(168 * 106);
        let mut rules = image.clone();
        for y in 0..100usize {
            for x in 0..160usize {
                let u = x.min(159 - x);
                let v = y.min(99 - y);
                let dx = (8 + radius).saturating_sub(u) as f32;
                let dy = (8 + radius).saturating_sub(v) as f32;
                let i = ((y + 3) * 168 + x + 4) * 4;
                let edge = dx.hypot(dy).round() as usize;
                if edge <= radius && edge + thickness > radius {
                    image[i..i + 3].fill(255 - paper);
                    if dx == 0. || dy == 0. {
                        rules[i..i + 3].fill(255 - paper);
                    }
                }
                if (36..50).contains(&x) && (33..47).contains(&y) {
                    image[i..i + 3].fill(255 - paper);
                }
            }
        }
        let mask = detect_dividers(&rules, (168, 106), region);
        assert_eq!(
            mask.iter().filter(|&&v| v).count(),
            2 * thickness * (144 + 84 - 4 * radius)
        );
        let result = simplify(
            &Pixels::from(image),
            (168, 106),
            region,
            SimplifyScope::Region,
            SimplifyPalette::Auto,
            2,
            &[],
            || false,
        )
        .unwrap();
        assert_eq!(
            result.placeholders.len(),
            1,
            "r={radius} thickness={thickness}: {:?}",
            result.placeholders
        );
        assert_eq!(result.placeholders[0].rect.x, 40);
        for (i, pixel) in result.patches[0].pixels.chunks_exact(4).enumerate() {
            if i % 160 < 32 || i % 160 > 52 || i / 160 < 30 || i / 160 > 50 {
                assert_eq!(pixel, [0; 4], "frame changed at {i}");
            }
        }
    }
}
