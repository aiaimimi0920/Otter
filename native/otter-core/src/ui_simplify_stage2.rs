//! Stage 2 of container-aware UI simplification:
//! Dual-signal hybrid foreground extraction combining OCR word/line boxes with
//! connected-component non-text UI control detection (avatars, buttons/pills, icons).
use super::{OcrWordBox, PlaceholderKind};
use crate::translation_block_layout::PixelRect;
use crate::translation_color_fit::{self as color, Rgb};
use std::collections::VecDeque;

const BG_DIFF_THRESHOLD: u16 = 78;
const MIN_COMPONENT_SIDE: usize = 6;
const MIN_COMPONENT_AREA: usize = 24;
const MAX_CC_QUEUE: usize = 131_072;

#[derive(Clone, Debug)]
pub(crate) struct RawElement {
    pub rect: PixelRect,
    pub kind: PlaceholderKind,
    pub dominant_rgb: Option<Rgb>,
    pub from_ocr: bool,
}

/// Extract hybrid OCR text bars and non-text UI controls inside `region` (global coordinates).
pub(crate) fn extract_elements(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
    ocr_words: &[OcrWordBox],
    granularity: u8,
) -> Vec<RawElement> {
    let mut elements = cluster_ocr_words(region, ocr_words, granularity);
    let mut ocr_mask = vec![false; region.width * region.height];
    for elem in &elements {
        mark_rect(&mut ocr_mask, region, elem.rect, 2);
    }

    let container_bg = build_container_background(source, size, region, divider_mask);
    let mut controls = extract_components(
        source,
        size,
        region,
        divider_mask,
        &ocr_mask,
        &container_bg,
        &elements,
    );

    // Promote solid-filled buttons/tags that enclose OCR text into a single RoundedPill.
    let mut consumed_ocr = vec![false; elements.len()];
    for ctrl in &mut controls {
        if ctrl.kind == PlaceholderKind::RoundedPill {
            for (i, text_el) in elements.iter().enumerate() {
                if !consumed_ocr[i] && encloses_or_overlaps(ctrl.rect, text_el.rect) {
                    consumed_ocr[i] = true;
                }
            }
        }
    }
    let mut merged = Vec::with_capacity(elements.len() + controls.len());
    for (i, el) in elements.drain(..).enumerate() {
        if !consumed_ocr[i] {
            merged.push(el);
        }
    }
    merged.extend(controls);
    merged
}

/// Cluster horizontally adjacent OCR words sharing a baseline, controlled by granularity (1..=3).
fn cluster_ocr_words(
    region: PixelRect,
    ocr_words: &[OcrWordBox],
    granularity: u8,
) -> Vec<RawElement> {
    let mut clipped: Vec<(PixelRect, u32)> = ocr_words
        .iter()
        .filter_map(|w| {
            let r = intersect(w.rect, region)?;
            (r.width >= 3 && r.height >= 4).then_some((r, w.text_height.max(r.height as u32)))
        })
        .collect();
    if clipped.is_empty() {
        return Vec::new();
    }
    let mut heights: Vec<u32> = clipped.iter().map(|&(_, h)| h).collect();
    heights.sort_unstable();
    let median_h = heights[heights.len() / 2].max(8) as f32;

    clipped.sort_by_key(|(r, _)| (r.y, r.x));
    let gap_mul = match granularity {
        1 => 0.9,
        3 => 3.5,
        _ => 1.8,
    };

    let mut groups: Vec<(PixelRect, u32)> = Vec::new();
    for (rect, th) in clipped {
        let mut merged = false;
        for (gr, gth) in groups.iter_mut().rev().take(16) {
            let v_overlap = gr
                .bottom()
                .min(rect.bottom())
                .saturating_sub(gr.y.max(rect.y));
            let min_h = gr.height.min(rect.height).max(1);
            let same_baseline = v_overlap * 2 >= min_h;
            let h_gap = if rect.x >= gr.right() {
                rect.x - gr.right()
            } else if gr.x >= rect.right() {
                gr.x - rect.right()
            } else {
                0
            };
            let max_gap = ((*gth).max(th) as f32 * gap_mul).round() as usize;
            if same_baseline && h_gap <= max_gap {
                *gr = gr.union(rect);
                *gth = (*gth).max(th);
                merged = true;
                break;
            }
        }
        if !merged {
            groups.push((rect, th));
        }
    }

    // In coarse granularity (3), merge vertically tight stacked body lines into block bars.
    if granularity >= 3 {
        let mut i = 0;
        while i < groups.len() {
            let mut j = i + 1;
            while j < groups.len() {
                let (a, ah) = groups[i];
                let (b, bh) = groups[j];
                let v_gap = b.y.saturating_sub(a.bottom());
                let x_close = a.x.abs_diff(b.x) <= 10;
                if x_close && v_gap <= (ah.min(bh) as usize / 2).max(4) && ah < 22 && bh < 22 {
                    groups[i] = (a.union(b), ah.max(bh));
                    groups.remove(j);
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
    }

    groups
        .into_iter()
        .map(|(rect, th)| {
            let is_title = (th as f32) >= median_h * 1.28 || th >= 22;
            RawElement {
                rect,
                kind: if is_title {
                    PlaceholderKind::TitleBar
                } else {
                    PlaceholderKind::BodyBar
                },
                dominant_rgb: None,
                from_ocr: true,
            }
        })
        .collect()
}

/// Compute authentic per-pixel container background RGB using divider-bounded regions
/// (4-connected flood-fill blocked by `divider_mask`), falling back to `32x32` tile medians
/// inside any single large container that spans multiple gradients.
fn build_container_background(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
) -> Vec<Rgb> {
    let (w, h) = (region.width, region.height);
    let area = w * h;
    let mut labels = vec![u32::MAX; area];
    let mut colors: Vec<Rgb> = Vec::new();
    let mut queue = VecDeque::new();
    let mut rs = Vec::with_capacity(256);
    let mut gs = Vec::with_capacity(256);
    let mut bs = Vec::with_capacity(256);

    for sy in 0..h {
        for sx in 0..w {
            let start = sy * w + sx;
            if divider_mask[start] || labels[start] != u32::MAX {
                continue;
            }
            let id = colors.len() as u32;
            labels[start] = id;
            queue.clear();
            queue.push_back((sx, sy));
            rs.clear();
            gs.clear();
            bs.clear();
            let mut visited = 0usize;
            while let Some((x, y)) = queue.pop_front() {
                if visited & 7 == 0 {
                    let rgb = color::read(source, size.0, region.x + x, region.y + y);
                    rs.push(rgb[0]);
                    gs.push(rgb[1]);
                    bs.push(rgb[2]);
                }
                visited += 1;
                if x > 0 {
                    let n = y * w + (x - 1);
                    if !divider_mask[n] && labels[n] == u32::MAX {
                        labels[n] = id;
                        queue.push_back((x - 1, y));
                    }
                }
                if x + 1 < w {
                    let n = y * w + (x + 1);
                    if !divider_mask[n] && labels[n] == u32::MAX {
                        labels[n] = id;
                        queue.push_back((x + 1, y));
                    }
                }
                if y > 0 {
                    let n = (y - 1) * w + x;
                    if !divider_mask[n] && labels[n] == u32::MAX {
                        labels[n] = id;
                        queue.push_back((x, y - 1));
                    }
                }
                if y + 1 < h {
                    let n = (y + 1) * w + x;
                    if !divider_mask[n] && labels[n] == u32::MAX {
                        labels[n] = id;
                        queue.push_back((x, y + 1));
                    }
                }
            }
            let bg = if rs.is_empty() {
                [240, 240, 240]
            } else {
                rs.sort_unstable();
                gs.sort_unstable();
                bs.sort_unstable();
                let m = rs.len() / 2;
                [rs[m], gs[m], bs[m]]
            };
            colors.push(bg);
        }
    }
    labels
        .into_iter()
        .map(|id| {
            if id == u32::MAX {
                [240, 240, 240]
            } else {
                colors[id as usize]
            }
        })
        .collect()
}

fn extract_components(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
    ocr_mask: &[bool],
    container_bg: &[Rgb],
    elements: &[RawElement],
) -> Vec<RawElement> {
    let (w, h) = (region.width, region.height);
    let mut fg = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if divider_mask[idx] || ocr_mask[idx] {
                continue;
            }
            let bg = container_bg[idx];
            let rgb = color::read(source, size.0, region.x + x, region.y + y);
            if color::ink_distance(rgb, bg) >= BG_DIFF_THRESHOLD {
                fg[idx] = true;
            }
        }
    }

    let mut visited = vec![false; w * h];
    let mut queue = VecDeque::new();
    let mut out = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            let start = sy * w + sx;
            if !fg[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            queue.clear();
            queue.push_back((sx, sy));
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (sx, sx, sy, sy);
            let mut count = 0usize;
            let mut sum_r = 0u64;
            let mut sum_g = 0u64;
            let mut sum_b = 0u64;
            let mut overflowed = false;

            while let Some((x, y)) = queue.pop_front() {
                count += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                let rgb = color::read(source, size.0, region.x + x, region.y + y);
                sum_r += u64::from(rgb[0]);
                sum_g += u64::from(rgb[1]);
                sum_b += u64::from(rgb[2]);
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(w - 1);
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(h - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let nidx = ny * w + nx;
                        if fg[nidx] && !visited[nidx] {
                            if queue.len() >= MAX_CC_QUEUE {
                                overflowed = true;
                                break;
                            }
                            visited[nidx] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }
            if overflowed {
                continue;
            }
            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            if bw < MIN_COMPONENT_SIDE || bh < MIN_COMPONENT_SIDE || count < MIN_COMPONENT_AREA {
                continue;
            }
            // Reject extreme-aspect hairline remnants or full-region background slabs.
            let aspect = bw as f32 / bh as f32;
            if aspect > 18.0 || aspect < 1.0 / 18.0 || (bw * bh) > (w * h * 65) / 100 {
                continue;
            }
            let fill_ratio = count as f32 / (bw * bh) as f32;
            let mean = [
                (sum_r / count as u64) as u8,
                (sum_g / count as u64) as u8,
                (sum_b / count as u64) as u8,
            ];
            let sat = mean.into_iter().max().unwrap() - mean.into_iter().min().unwrap();
            let elem_rect = PixelRect {
                x: region.x + min_x,
                y: region.y + min_y,
                width: bw,
                height: bh,
            };
            let wraps_ocr = elements
                .iter()
                .any(|el| encloses_or_overlaps(elem_rect, el.rect));
            let pill_fill = if wraps_ocr { 0.40 } else { 0.65 };
            let kind = if !wraps_ocr
                && (12..=64).contains(&bw)
                && (12..=64).contains(&bh)
                && (0.75..=1.35).contains(&aspect)
                && (0.50..=0.88).contains(&fill_ratio)
            {
                PlaceholderKind::Circle
            } else if bw >= 28
                && bh >= 16
                && bh <= 64
                && fill_ratio >= pill_fill
                && (sat >= 24 || aspect >= 1.5 || wraps_ocr)
            {
                PlaceholderKind::RoundedPill
            } else if (12..=64).contains(&bw)
                && (12..=64).contains(&bh)
                && (0.75..=1.35).contains(&aspect)
                && fill_ratio >= 0.50
            {
                PlaceholderKind::Circle
            } else if bw >= 10 && bh >= 10 {
                PlaceholderKind::RoundedRect
            } else {
                continue;
            };
            out.push(RawElement {
                rect: elem_rect,
                kind,
                dominant_rgb: Some(mean),
                from_ocr: false,
            });
        }
    }
    out
}

fn mark_rect(mask: &mut [bool], region: PixelRect, rect: PixelRect, pad: usize) {
    let x0 = rect.x.saturating_sub(region.x.saturating_add(pad));
    let y0 = rect.y.saturating_sub(region.y.saturating_add(pad));
    let x1 = rect
        .right()
        .saturating_sub(region.x)
        .saturating_add(pad)
        .min(region.width);
    let y1 = rect
        .bottom()
        .saturating_sub(region.y)
        .saturating_add(pad)
        .min(region.height);
    for y in y0..y1 {
        let row = y * region.width;
        mask[row + x0..row + x1].fill(true);
    }
}

fn intersect(a: PixelRect, b: PixelRect) -> Option<PixelRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 > x0 && y1 > y0).then(|| PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

fn encloses_or_overlaps(outer: PixelRect, inner: PixelRect) -> bool {
    let Some(inter) = intersect(outer, inner) else {
        return false;
    };
    let inter_area = inter.width * inter.height;
    inter_area * 2 >= inner.width * inner.height
}
