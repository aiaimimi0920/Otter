//! Recover complete capsule faces before colour segmentation breaks up their labels.
use super::{stage2::RawElement, PixelRect, PlaceholderKind};
use crate::translation_color_fit as color;

pub(super) struct Mask<'a> {
    pub region: PixelRect,
    pub fg: &'a [bool],
    pub rules: &'a [bool],
}

impl Mask<'_> {
    fn index(&self, x: usize, y: usize) -> usize {
        (y - self.region.y) * self.region.width + x - self.region.x
    }

    // A thin capsule is two curved end caps separated by a pair of protected
    // rules. Require both rails to terminate at the caps, not a table border.
    pub fn outline(&self, a: PixelRect, b: PixelRect) -> Option<PixelRect> {
        if a.y.abs_diff(b.y) > 2
            || a.bottom().abs_diff(b.bottom()) > 2
            || a.width.abs_diff(b.width) > 3
            || b.x < a.right() + 24
            || b.right() - a.x < 2 * a.height
            || b.right() - a.x > 18 * a.height
        {
            return None;
        }
        let rail = |y| {
            let start = self.index(a.right() + 2, y);
            let end = self.index(b.x - 2, y);
            !self.rules[self.index(a.x, y)]
                && !self.rules[self.index(b.right() - 1, y)]
                && self.rules[start..end].iter().all(|&v| v)
        };
        let top = (a.y.saturating_sub(2).max(self.region.y)..=a.y + 1).find(|&y| rail(y))?;
        let bottom = (a.bottom() - 2..=(a.bottom() + 1).min(self.region.bottom() - 1))
            .rev()
            .find(|&y| rail(y))?
            + 1;
        let mid = (top + bottom) / 2;
        // Reject corners of rectangular cards, and empty decorations.
        for x in [a.x, b.right() - 1] {
            if !self.fg[self.index(x, mid)]
                || self.fg[self.index(x, top + 3)]
                || self.fg[self.index(x, bottom - 4)]
            {
                return None;
            }
        }
        let center = (a.x + b.right()) / 2;
        let half = (bottom - top) / 2;
        if !(mid - half / 2..mid + half / 2).any(|y| {
            let i = self.index(center - half, y);
            self.fg[i..i + 2 * half].contains(&true)
        }) {
            return None;
        }
        Some(PixelRect {
            x: a.x,
            y: top,
            width: b.right() - a.x,
            height: bottom - top,
        })
    }

    // A large action can touch an illustration that projects below its lower
    // edge. Recover the face from the full-width rows, not the union's height.
    pub fn filled(
        &self,
        r: PixelRect,
        count: usize,
        src: &[u8],
        stride: usize,
    ) -> Option<(RawElement, Option<PixelRect>)> {
        if !(36..=192).contains(&r.height)
            || r.width < r.height * 2
            || r.width > 2048
            || count < r.width * r.height / 3
        {
            return None;
        }
        let row = |y| {
            let i = self.index(r.x, y);
            &self.fg[i..i + r.width]
        };
        let wide = |y| row(y).iter().filter(|&&b| b).count() * 4 >= r.width * 3;
        let end = (r.y..r.bottom()).rev().find(|&y| wide(y))? + 1;
        let h = end - r.y;
        if !(36..=112).contains(&h)
            || r.width > 18 * h
            || r.bottom() - end > h
            || !wide(r.y)
            || !(r.y + 2..end - 2).all(wide)
        {
            return None;
        }
        for y in [r.y, end - 1] {
            let edge = row(y);
            let left = edge.iter().position(|&b| b)?;
            let right = edge.iter().rev().position(|&b| b)?;
            if left < h / 5 || left > h / 2 + 2 || left.abs_diff(right) > 3 {
                return None;
            }
        }
        let mid = row(r.y + h / 2);
        if !mid[0] || !mid[r.width - 1] {
            return None;
        }
        let face = color::read(src, stride, r.x + h / 2, r.y + h / 3);
        // A banner or photo cannot qualify solely by having rounded corners.
        for y in [r.y + 2, end - 3] {
            let matches = (r.x + h / 2..r.right() - h / 2)
                .step_by(3)
                .filter(|&x| color::ink_distance(color::read(src, stride, x, y), face) < 48)
                .count();
            if matches * 3 * 4 < (r.width - h) * 3 {
                return None;
            }
        }
        let spill = if end == r.bottom() {
            None
        } else {
            let mut left = r.width;
            let mut right = 0;
            for y in end..r.bottom() {
                let line = row(y);
                left = left.min(line.iter().position(|&b| b)?);
                right = right.max(line.iter().rposition(|&b| b)? + 1);
                if left < h / 2
                    || right + h / 2 > r.width
                    || right - left > h * 2
                    || right - left > r.width / 4
                {
                    return None;
                }
            }
            // Only clear an attached, cropped overlay, never the next row.
            if r.bottom() != self.region.bottom() || r.bottom() * stride * 4 != src.len() {
                return None;
            }
            Some(PixelRect {
                x: r.x + left,
                y: end,
                width: right - left,
                height: r.bottom() - end,
            })
        };
        Some((
            RawElement {
                rect: PixelRect { height: h, ..r },
                kind: PlaceholderKind::RoundedPill,
                dominant_rgb: Some(face),
            },
            spill,
        ))
    }
}
