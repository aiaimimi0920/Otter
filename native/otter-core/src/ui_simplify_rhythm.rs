//! Align repeated cells and marked headings without crossing protected content.
use super::{PixelRect, Placeholder, PlaceholderKind};
use crate::translation_color_fit as color;

fn overlaps(a: PixelRect, b: PixelRect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

struct Paper<'a> {
    source: &'a [u8],
    size: (usize, usize),
    region: PixelRect,
    rules: &'a [bool],
    focus: Option<PixelRect>,
}

impl Paper<'_> {
    // The renderer already erases a one-pixel glyph fringe. Only require
    // unmarked paper in the additional area, including the new erase fringe.
    fn extend(&self, items: &mut [Placeholder], i: usize, proposed: PixelRect) {
        let p = items[i];
        if p.rect == proposed {
            return;
        }
        let outer = proposed.padded(1, self.size);
        if self.focus.is_some_and(|f| overlaps(outer, f))
            || items
                .iter()
                .enumerate()
                .any(|(j, other)| i != j && overlaps(outer, other.rect))
        {
            return;
        }
        let old = p.rect.padded(1, self.size);
        let region = self.region;
        for y in outer.y.max(region.y)..outer.bottom().min(region.bottom()) {
            let left = outer.x.max(region.x);
            let right = outer.right().min(region.right());
            let added = if y >= old.y && y < old.bottom() {
                (left..old.x).chain(old.right()..right)
            } else {
                (left..right).chain(right..right)
            };
            for x in added {
                if self.rules[(y - region.y) * region.width + x - region.x]
                    || color::ink_distance(
                        color::read(self.source, self.size.0, x, y),
                        p.container_bg,
                    ) > 28
                {
                    return;
                }
            }
        }
        items[i].rect = proposed;
    }

    // Opening punctuation can shift a pinned heading by nearly one em. Use
    // the smallest existing indent only among rows with the same marker rail.
    fn align_markers(&self, items: &mut [Placeholder]) {
        let mut marked = Vec::new();
        for marker in items.iter().filter(|p| {
            p.kind == PlaceholderKind::Circle && p.rect.width <= 18 && p.rect.height > p.rect.width
        }) {
            let m = marker.rect;
            if let Some((i, title)) = items
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    let r = p.rect;
                    p.kind == PlaceholderKind::TitleBar
                        && r.height <= 48
                        && r.width >= r.height * 2
                        && r.x >= m.right() + 4
                        && r.x <= m.right() + r.height
                        && (r.y + r.height / 2).abs_diff(m.y + m.height / 2) <= 3
                })
                .min_by_key(|(_, p)| p.rect.x)
            {
                marked.push((m.right(), title.rect.x, i));
            }
        }
        marked.sort_unstable();
        for group in marked.chunk_by(|a, b| a.0 == b.0) {
            let left = group[0].1;
            for &(_, _, i) in &group[1..] {
                let r = items[i].rect;
                if r.x > left {
                    self.extend(
                        items,
                        i,
                        PixelRect {
                            x: left,
                            width: r.right() - left,
                            ..r
                        },
                    );
                }
            }
        }
    }
}

/// Repeated, centred values form a column. Use the same footprint across
/// rows instead of reproducing the digit count as dots and narrow slivers.
pub(super) fn align(
    items: &mut [Placeholder],
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    rules: &[bool],
    focus: Option<PixelRect>,
) {
    let paper = Paper {
        source,
        size,
        region,
        rules,
        focus,
    };
    paper.align_markers(items);
    let mut rows = Vec::new();
    let mut cells: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let r = p.rect;
            (p.kind == PlaceholderKind::BodyBar
                && (8..=40).contains(&r.height)
                && r.width <= 4 * r.height)
                .then_some((r.x + r.width / 2, i))
        })
        .collect();
    cells.sort_unstable();
    let mut start = 0;
    while start < cells.len() {
        let x = cells[start].0;
        let end = start + cells[start..].partition_point(|&(cx, _)| cx <= x + 4);
        let group = &mut cells[start..end];
        start = end;
        if group.len() < 3 {
            continue;
        }
        group.sort_unstable_by_key(|&(_, i)| items[i].rect.y);
        let first = items[group[0].1].rect;
        let mut left = first.x;
        let mut right = first.right();
        let mut prev = first;
        let consistent = group[1..].iter().all(|&(_, i)| {
            let r = items[i].rect;
            let ok = r.y >= prev.bottom()
                && r.y - prev.bottom() <= first.height * 8
                && first.height.abs_diff(r.height) <= first.height / 4;
            left = left.min(r.x);
            right = right.max(r.right());
            prev = r;
            ok
        });
        if !consistent {
            continue;
        }
        for &(_, i) in group.iter() {
            let r = items[i].rect;
            let proposed = PixelRect {
                x: left,
                width: right - left,
                ..r
            };
            if proposed.width - r.width <= 3 * r.height {
                paper.extend(items, i, proposed);
                rows.push((r.y, i));
            }
        }
    }
    // OCR ascenders differ slightly even in a single table row. Expand to
    // the shared vertical span rather than moving any original ink out of it.
    rows.sort_unstable();
    let mut pending = rows.as_slice();
    while let Some(&(top, first)) = pending.first() {
        let n = pending.partition_point(|&(y, _)| y <= top + 2);
        let (row, tail) = pending.split_at(n);
        pending = tail;
        if n < 2 {
            continue;
        }
        let bottom = row
            .iter()
            .map(|&(_, i)| items[i].rect.bottom())
            .max()
            .unwrap();
        if bottom - top > items[first].rect.height + 2 {
            continue;
        }
        for &(_, i) in row {
            let r = items[i].rect;
            if bottom - top <= r.height + 2 {
                paper.extend(
                    items,
                    i,
                    PixelRect {
                        y: top,
                        height: bottom - top,
                        ..r
                    },
                );
            }
        }
    }
}
