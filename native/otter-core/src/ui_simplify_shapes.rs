//! Resolve compact silhouettes before OCR and colour edges split their interiors.
use super::{
    stage2::RawElement, InpaintError, OcrWordBox, PixelRect, PlaceholderKind, MAX_CC_QUEUE,
    MAX_PLACEHOLDERS,
};
use crate::translation_color_fit::{self as color, Rgb};
use std::collections::VecDeque;

pub(super) struct Component {
    pub rect: PixelRect,
    pub count: usize,
    pub mean: Rgb,
}

/// First pass follows the outline across colour changes. The second pass still
/// separates e.g. a button from a panel with a different background colour.
pub(super) fn components(
    source: &[u8],
    stride: usize,
    region: PixelRect,
    mut fg: Vec<bool>,
    split_colors: bool,
    cancelled: &dyn Fn() -> bool,
    mut visit: impl FnMut(Component) -> Result<(), InpaintError>,
) -> Result<(), InpaintError> {
    let (w, h) = (region.width, region.height);
    let mut queue = VecDeque::new();
    let read = |x, y| color::read(source, stride, region.x + x, region.y + y);
    for seed in 0..fg.len() {
        if seed % 16384 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        if !fg[seed] {
            continue;
        }
        fg[seed] = false;
        queue.push_back(seed);
        let (mut x0, mut y0, mut x1, mut y1) = (seed % w, seed / w, seed % w, seed / w);
        let mut count = 0;
        let mut sums = [0u64; 3];
        while let Some(i) = queue.pop_front() {
            count += 1;
            if count % 8192 == 0 && cancelled() {
                return Err(InpaintError::Cancelled);
            }
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            let rgb = if split_colors {
                let rgb = read(x, y);
                for c in 0..3 {
                    sums[c] += u64::from(rgb[c]);
                }
                rgb
            } else {
                [0; 3]
            };
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let next = ny * w + nx;
                    if !fg[next] || (split_colors && color::ink_distance(rgb, read(nx, ny)) > 180) {
                        continue;
                    }
                    if queue.len() >= MAX_CC_QUEUE {
                        return Err(InpaintError::Budget);
                    }
                    fg[next] = false;
                    queue.push_back(next);
                }
            }
        }
        let rect = PixelRect {
            x: region.x + x0,
            y: region.y + y0,
            width: x1 - x0 + 1,
            height: y1 - y0 + 1,
        };
        if rect.width >= 6 && rect.height >= 6 && count >= 24 {
            visit(Component {
                rect,
                count,
                mean: sums.map(|sum| (sum / count as u64) as u8),
            })?;
        }
    }
    Ok(())
}

pub(super) fn siblings(a: PixelRect, b: PixelRect) -> bool {
    let d = a.width.min(b.width);
    let gap = a.x.max(b.x).saturating_sub(a.right().min(b.right()));
    (2..=d / 2).contains(&gap)
        && a.width.abs_diff(b.width) <= d / 5
        && (a.y + a.height / 2).abs_diff(b.y + b.height / 2) <= 2
}

// Detached stems on compact pin icons are too small to survive the text pass.
fn pin_bottom(r: PixelRect, fg: &[bool], region: PixelRect) -> Option<usize> {
    let top = r.bottom();
    let center = r.x + r.width / 2;
    let mut end = top;
    for y in top..(top + r.height).min(region.bottom()) {
        let row = (y - region.y) * region.width;
        let mut width = 0;
        for x in r.x..r.right() {
            if fg[row + x - region.x] {
                if x.abs_diff(center) > 2 {
                    return None;
                }
                width += 1;
            }
        }
        if width > 4 {
            return None;
        }
        if width > 0 {
            end = y + 1;
        } else if end > top || y >= top + 2 {
            break;
        }
    }
    (end >= top + 4 && end <= top + r.height * 2 / 3).then_some(end)
}

// Check the silhouette at two radii. Area alone admits square panels and
// curved text; the centre may contain any number of colours or holes.
fn disk(c: &Component, fg: &[bool], region: PixelRect) -> bool {
    let r = c.rect;
    let area = r.width * r.height;
    if !(18..=384).contains(&r.width) || c.count * 100 < area * 60 || c.count * 100 > area * 86 {
        return false;
    }
    let at = |u: usize, v: usize| fg[(r.y - region.y + v) * region.width + r.x - region.x + u];
    for right in [false, true] {
        for bottom in [false, true] {
            let x = |d| if right { r.width - 1 - d } else { d };
            let y = |d| if bottom { r.height - 1 - d } else { d };
            // A second panel may occupy the corner, separated by a thin rim.
            if r.width <= 64 && at(x(r.width / 10), y(r.height / 10)) {
                return false;
            }
            if (r.width / 12..=r.width / 6).all(|d| at(x(d), y(d))) {
                return false;
            }
        }
    }
    let (dx, dy) = (r.width / 10, r.height / 10);
    [
        at(dx, r.height / 2),
        at(r.width - 1 - dx, r.height / 2),
        at(r.width / 2, dy),
        at(r.width / 2, r.height - 1 - dy),
    ]
    .into_iter()
    .filter(|&hit| hit)
    .count()
        >= 3
}

// A narrow gutter followed by another tall stem usually belongs to the
// same word. Test both sides so round initials and CJK glyphs don't become
// avatars just because the next character is nearly solid.
fn touches_text(r: PixelRect, fg: &[bool], region: PixelRect) -> bool {
    let left = r.x.saturating_sub(4).max(region.x)..r.x;
    let right = r.right()..(r.right() + 4).min(region.right());
    left.chain(right).any(|x| {
        (r.y..r.bottom())
            .filter(|&y| fg[(y - region.y) * region.width + x - region.x])
            .count()
            * 3
            >= r.height
    })
}

// Match a thin circular outline, including a hollow menu with a disconnected
// centre. Require the rim on all axes and diagonals, not just a low fill ratio.
fn ring(c: &Component, fg: &[bool], region: PixelRect) -> bool {
    let r = c.rect;
    if !(30..=64).contains(&r.width) || c.count * 4 > r.width * r.height {
        return false;
    }
    let at = |x, y| fg[(r.y + y - region.y) * region.width + r.x + x - region.x];
    for u in [0, r.width - 1] {
        for v in [0, r.height - 1] {
            if !(0..=2).any(|d| at(u, r.height / 2 + d))
                || !(0..=2).any(|d| at(r.width / 2 + d, v))
                || !(r.width / 8..=r.width / 5).any(|d| at(u.abs_diff(d), v.abs_diff(d)))
                || at(u.abs_diff(r.width / 12), v.abs_diff(r.height / 12))
            {
                return false;
            }
        }
    }
    true
}

// A tile can be only a few shades away from the card, below the foreground
// threshold. Expand around a compact mark only for four matching flat edges.
fn tile_backing(
    source: &[u8],
    stride: usize,
    region: PixelRect,
    mark: PixelRect,
) -> Option<PixelRect> {
    if !(18..=32).contains(&mark.width) {
        return None;
    }
    let (cx, cy) = (mark.x + mark.width / 2, mark.y + mark.height / 2);
    let sample = |x, y| color::read(source, stride, x, y);
    for d in mark.width.max(mark.height).div_ceil(2) + 3..=mark.width / 2 + 9 {
        if cx < region.x + d + 2
            || cy < region.y + d + 2
            || cx + d + 2 >= region.right()
            || cy + d + 2 >= region.bottom()
        {
            break;
        }
        let outer = sample(cx - d - 2, cy);
        let inner = sample(cx - d + 1, cy);
        if !(35..=154).contains(&color::ink_distance(inner, outer)) {
            continue;
        }
        let edge = |radius: usize, offset: usize| {
            [
                sample(cx - radius, cy + offset - 6),
                sample(cx + radius - 1, cy + offset - 6),
                sample(cx + offset - 6, cy - radius),
                sample(cx + offset - 6, cy + radius - 1),
            ]
        };
        let matches = |radius, reference, tolerance| {
            (0..=12).step_by(2).all(|i| {
                edge(radius, i)
                    .iter()
                    .all(|&p| color::ink_distance(p, reference) <= tolerance)
            })
        };
        if matches(d - 1, inner, 35)
            && matches(d, inner, 35)
            && matches(d + 1, outer, 7)
            && matches(d + 2, outer, 7)
        {
            return Some(PixelRect {
                x: cx - d,
                y: cy - d,
                width: 2 * d,
                height: 2 * d,
            });
        }
    }
    None
}

// Compact outlined controls (such as a calendar) have a header rule, two
// rails and an open lower panel. A boxed letter alone is not enough.
fn panel_icon(r: PixelRect, fg: &[bool], region: PixelRect) -> bool {
    if r.width > 30 || !isolated_tile(r, fg, region) {
        return false;
    }
    let at = |x, y| fg[(r.y + y - region.y) * region.width + r.x + x - region.x];
    let row = |y| (r.width / 4..3 * r.width / 4).all(|x| at(x, y));
    let h = r.height;
    (0..h / 4).any(row)
        && (h / 3..h / 2).any(row)
        && (h - 3..h).any(row)
        && (h / 2..h * 3 / 4).all(|y| {
            at(2, y) && at(r.width - 3, y) && (r.width / 4..3 * r.width / 4).all(|x| !at(x, y))
        })
}

// A lone back chevron otherwise degenerates to a tiny text bar. Expand
// horizontally only on empty paper; never consume a neighbouring label.
fn chevron(r: PixelRect, fg: &[bool], region: PixelRect) -> Option<PixelRect> {
    if !(16..=28).contains(&r.height) || !(r.height / 2..=r.height * 2 / 3).contains(&r.width) {
        return None;
    }
    let x = r.x.checked_sub((r.height - r.width) / 2)?;
    let tile = PixelRect {
        x,
        width: r.height,
        ..r
    };
    if !isolated_tile(tile, fg, region) {
        return None;
    }
    let at = |x, y| fg[(r.y + y - region.y) * region.width + x - region.x];
    let tip = r.height / 2;
    let points =
        |head, tail| at(head, tip) && !at(tail, tip) && at(tail, 1) && at(tail, r.height - 2);
    ((points(r.x + 1, r.right() - 3) || points(r.right() - 2, r.x + 2))
        && (0..r.height).all(|y| (x..r.x).chain(r.right()..tile.right()).all(|u| !at(u, y))))
    .then_some(tile)
}

// Disconnected strokes of a toolbar glyph can overlap in both projections.
// Require empty paper around the union so adjacent text cannot seed a tile.
fn isolated_tile(r: PixelRect, fg: &[bool], region: PixelRect) -> bool {
    if r.width.abs_diff(r.height) > 3
        || r.x < region.x + 2
        || r.y < region.y + 2
        || r.right() + 2 > region.right()
        || r.bottom() + 2 > region.bottom()
    {
        return false;
    }
    let at = |x, y| fg[(y - region.y) * region.width + x - region.x];
    !touches_text(r, fg, region)
        && (r.y - 2..r.bottom() + 2).all(|y| !at(r.x - 2, y) && !at(r.right() + 1, y))
        && (r.x - 2..r.right() + 2).all(|x| !at(x, r.y - 2) && !at(x, r.bottom() + 1))
}

pub(super) fn take_icons(
    source: &[u8],
    stride: usize,
    region: PixelRect,
    rules: &[bool],
    fg: &mut [bool],
    words: &mut Vec<OcrWordBox>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<RawElement>, Vec<PixelRect>), InpaintError> {
    let mut squares = Vec::new();
    let mut icons = Vec::new();
    let mut caps = Vec::new();
    let mut strokes: Vec<PixelRect> = Vec::new();
    let mut clear = Vec::new();
    let mask = super::buttons::Mask { region, fg, rules };
    components(source, stride, region, fg.to_vec(), false, cancelled, |c| {
        let r = c.rect;
        if let Some((button, spill)) = mask.filled(r, c.count, source, stride) {
            if icons.len() >= MAX_PLACEHOLDERS {
                return Err(InpaintError::Budget);
            }
            icons.push(button);
            clear.extend(spill);
            return Ok(());
        }
        if (18..=96).contains(&r.height)
            && (r.width * 2).abs_diff(r.height) <= 12
            && c.count <= r.height * 5
            && c.count >= r.height
        {
            if caps.len() >= MAX_PLACEHOLDERS {
                return Err(InpaintError::Budget);
            }
            caps.push(r);
        }
        if (22..=40).contains(&r.height)
            && (14..=40).contains(&r.width)
            && c.count * 5 <= r.width * r.height * 2
        {
            if let Some(other) = strokes.iter_mut().rev().take(24).find(|p| {
                let u = p.union(r);
                u.width <= 40
                    && u.height <= 40
                    && u.width + 3 < p.width + r.width
                    && u.height + 8 < p.height + r.height
            }) {
                *other = other.union(r);
            } else {
                if strokes.len() >= MAX_PLACEHOLDERS * 2 {
                    return Err(InpaintError::Budget);
                }
                strokes.push(r);
            }
        }
        if r.width.abs_diff(r.height) > 2 {
            if let Some(rect) = chevron(r, fg, region) {
                if icons.len() >= MAX_PLACEHOLDERS {
                    return Err(InpaintError::Budget);
                }
                icons.push(RawElement {
                    rect,
                    kind: PlaceholderKind::RoundedRect,
                    dominant_rgb: None,
                });
            }
            return Ok(());
        }
        if (18..=384).contains(&r.width) && c.count >= r.width * 2 {
            if squares.len() >= MAX_PLACEHOLDERS * 2 {
                return Err(InpaintError::Budget);
            }
            squares.push(c);
        } else if (10..=17).contains(&r.width) && c.count * 2 >= r.width * r.height {
            if let Some(bottom) = pin_bottom(r, fg, region) {
                if icons.len() >= MAX_PLACEHOLDERS {
                    return Err(InpaintError::Budget);
                }
                icons.push(RawElement {
                    rect: PixelRect {
                        height: bottom - r.y,
                        ..r
                    },
                    kind: PlaceholderKind::Circle,
                    dominant_rgb: None,
                });
            }
        }
        Ok(())
    })?;
    caps.sort_unstable_by_key(|r| (r.y, r.x));
    for (i, &a) in caps.iter().enumerate() {
        if i % 64 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for &b in caps[i + 1..].iter().take_while(|b| b.y <= a.y + 2) {
            let (left, right) = if a.x < b.x { (a, b) } else { (b, a) };
            if let Some(rect) = mask.outline(left, right) {
                if icons.len() >= MAX_PLACEHOLDERS {
                    return Err(InpaintError::Budget);
                }
                icons.push(RawElement {
                    rect,
                    kind: PlaceholderKind::RoundedPill,
                    dominant_rgb: None,
                });
                break;
            }
        }
    }
    // Dense siblings establish a row. A thin ring with a white interior is
    // allowed in that row, but ordinary isolated glyphs are not avatar seeds.
    let dense = |c: &Component| c.count * 100 >= c.rect.width * c.rect.height * 72;
    for (i, c) in squares.iter().enumerate() {
        if i % 64 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        if c.rect.width < 28 && touches_text(c.rect, fg, region) {
            continue;
        }
        let backing = tile_backing(source, stride, region, c.rect);
        let row = (28..=64).contains(&c.rect.width)
            && squares.iter().any(|other| {
                other.rect.width <= 64 && (dense(c) || dense(other)) && siblings(c.rect, other.rect)
            });
        let kind = if backing.is_some() || panel_icon(c.rect, fg, region) {
            PlaceholderKind::RoundedRect
        } else if row || disk(c, fg, region) || ring(c, fg, region) {
            PlaceholderKind::Circle
        } else if super::fragments::leading_symbol(c, words, source, stride)
            && isolated_tile(c.rect, fg, region)
        {
            PlaceholderKind::RoundedRect
        } else if (18..=64).contains(&c.rect.width)
            && c.count * 10 >= c.rect.width * c.rect.height * 9
        {
            // Keep the legacy avatar classifier for miniature coloured faces;
            // neutral solid logo tiles should not turn into avatar dots.
            let [r, g, b] = color::read(
                source,
                stride,
                c.rect.x + c.rect.width / 2,
                c.rect.y + c.rect.height / 2,
            );
            if c.rect.width < 30 && r.max(g).max(b) - r.min(g).min(b) >= 32 {
                continue;
            }
            PlaceholderKind::RoundedRect
        } else {
            continue;
        };
        if icons.len() >= MAX_PLACEHOLDERS {
            return Err(InpaintError::Budget);
        }
        let dominant_rgb = if !row && kind == PlaceholderKind::Circle && c.rect.width <= 28 {
            let bg = super::stage1::sample_local_container_bg(
                source,
                (stride, source.len() / 4 / stride),
                region,
                rules,
                c.rect,
            );
            super::tones::accent(source, stride, c.rect, bg)
        } else {
            None
        };
        icons.push(RawElement {
            rect: backing.unwrap_or(c.rect),
            kind,
            dominant_rgb,
        });
    }
    for (i, rect) in strokes.into_iter().enumerate() {
        if i % 64 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        if isolated_tile(rect, fg, region) && !icons.iter().any(|p| p.rect.union(rect) == p.rect) {
            if icons.len() >= MAX_PLACEHOLDERS {
                return Err(InpaintError::Budget);
            }
            icons.push(RawElement {
                rect,
                kind: PlaceholderKind::RoundedRect,
                dominant_rgb: None,
            });
        }
    }
    if icons.is_empty() {
        return Ok((icons, clear));
    }
    for r in icons.iter().map(|i| i.rect).chain(clear.iter().copied()) {
        for y in r.y..r.bottom() {
            let start = (y - region.y) * region.width + r.x - region.x;
            fg[start..start + r.width].fill(false);
        }
    }
    words.retain_mut(|word| {
        let b = word.rect;
        let mut covered = 0;
        for a in icons.iter().map(|i| i.rect).chain(clear.iter().copied()) {
            let width = a.right().min(b.right()).saturating_sub(a.x.max(b.x));
            let height = a.bottom().min(b.bottom()).saturating_sub(a.y.max(b.y));
            if height * 2 >= b.height {
                covered += width;
                // The same OCR line may include a leading icon or trailing badge.
                let w = &mut word.rect;
                if a.x <= w.x + 2 && a.right() > w.x && a.right() < w.right() {
                    w.width = w.right() - a.right();
                    w.x = a.right();
                } else if a.x < w.right() && a.right() >= w.right() && a.x > w.x {
                    w.width = a.x - w.x;
                }
            }
        }
        (word.rect != b && super::fragments::trim_label(&mut word.rect, fg, region))
            || covered * 2 < b.width
    });
    Ok((icons, clear))
}
