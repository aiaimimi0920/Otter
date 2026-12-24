//! Low-contrast key faces fall below the component threshold. Use existing ink
//! as seeds, then require a complete raised face and a matching sibling.
use super::{stage2::RawElement, InpaintError, PixelRect, PlaceholderKind, MAX_PLACEHOLDERS};
use crate::translation_color_fit as color;

struct Region<'a> {
    source: &'a [u8],
    stride: usize,
    bounds: PixelRect,
    rules: &'a [bool],
}

impl Region<'_> {
    fn level(&self, x: usize, y: usize) -> usize {
        color::lightness(color::read(self.source, self.stride, x, y))
    }

    fn key(&self, x: usize, top: usize) -> Option<PixelRect> {
        let bg = self.level(x, top - 1);
        let face = self.level(x, top + 2);
        if !(9..=30).contains(&face.abs_diff(bg))
            || self.level(x, top).abs_diff(bg) < 6
            || self.level(x, top + 1).abs_diff(face) > 4
        {
            return None;
        }
        for y in [top - 1, top + 2] {
            let rgb = color::read(self.source, self.stride, x, y);
            if rgb.iter().max()? - rgb.iter().min()? > 12 {
                return None;
            }
        }
        // The third scanline spans the rounded corners but not the label.
        let on_face = |u| (6..=48).contains(&self.level(u, top + 2).abs_diff(bg));
        let mut a = x;
        let mut b = x + 1;
        while a > self.bounds.x && x - a < 96 && on_face(a - 1) {
            a -= 1;
        }
        while b < self.bounds.right() && b - a <= 96 && on_face(b) {
            b += 1;
        }
        if a == self.bounds.x || b == self.bounds.right() || !(14..=96).contains(&(b - a)) {
            return None;
        }
        let paper = |u, y| self.level(u, y).abs_diff(bg) <= 3;
        if !paper(a - 1, top + 2)
            || !paper(b, top + 2)
            || !(a + 3..b - 3).all(|u| {
                paper(u, top - 1)
                    && self.level(u, top + 2).abs_diff(face) <= 3
                    && self.level(u, top).abs_diff(bg) >= 6
            })
        {
            return None;
        }
        // A dark bevel can be the same shade as the row. Confirm the return
        // to paper on two lines rather than stopping inside the bottom edge.
        let bottom = (top + 3..(self.bounds.bottom() - 1).min(top + 31)).find(|&v| {
            paper(a + 3, v) && paper(b - 4, v) && paper(a + 3, v + 1) && paper(b - 4, v + 1)
        })?;
        if bottom - top < 13
            || !(a + 3..b - 3)
                .all(|u| paper(u, bottom) && self.level(u, bottom - 1).abs_diff(bg) >= 5)
        {
            return None;
        }
        if !(top + 3..bottom - 2)
            .any(|y| (a + 2..b - 2).any(|u| self.level(u, y).abs_diff(face) > 45))
        {
            return None;
        }
        Some(PixelRect {
            x: a,
            y: top,
            width: b - a,
            height: bottom - top,
        })
    }

    fn adjacent(&self, a: PixelRect, b: PixelRect) -> bool {
        if a.y != b.y || a.height != b.height || b.x < a.right() || b.x - a.right() > a.height {
            return false;
        }
        // A short plus sign may sit in the gap, but never cross a column rule.
        (a.y..a.bottom()).all(|y| {
            let offset = (y - self.bounds.y) * self.bounds.width;
            !self.rules[offset + (a.right() - self.bounds.x)..offset + (b.x - self.bounds.x)]
                .contains(&true)
        })
    }
}

pub(super) fn group(
    elements: &mut Vec<RawElement>,
    source: &[u8],
    stride: usize,
    bounds: PixelRect,
    rules: &[bool],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), InpaintError> {
    let image = Region {
        source,
        stride,
        bounds,
        rules,
    };
    let mut keys = Vec::new();
    for el in elements.iter() {
        let r = el.rect;
        if r.height > 30 || r.width > 320 {
            continue;
        }
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        let mut x = r.x + r.width.min(8) / 2;
        while x < r.right() {
            let range = r.y.saturating_sub(12).max(bounds.y + 1)
                ..=(r.y + 1).min(bounds.bottom().saturating_sub(14));
            if let Some(key) = range
                .filter_map(|top| image.key(x, top))
                .find(|k| k.bottom() >= r.bottom().saturating_sub(1))
            {
                if keys.len() >= MAX_PLACEHOLDERS {
                    return Err(InpaintError::Budget);
                }
                keys.push(key);
                x = key.right() + 4;
            } else {
                x += 9;
            }
        }
    }
    keys.sort_unstable_by_key(|r| (r.y, r.x, r.width, r.height));
    keys.dedup();
    let mut i = 0;
    while i < keys.len() {
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        let mut row = keys[i];
        i += 1;
        let start = i;
        while i < keys.len() && image.adjacent(row, keys[i]) {
            row = row.union(keys[i]);
            i += 1;
        }
        if i == start
            && !keys.iter().any(|k| {
                k.x.abs_diff(row.x) <= 2
                    && k.height == row.height
                    && (row.height..=row.height * 3).contains(&k.y.abs_diff(row.y))
            })
        {
            continue;
        }
        let count = elements.len();
        elements.retain(|el| {
            let r = el.rect;
            r.x + 1 < row.x
                || r.y + 1 < row.y
                || r.right() > row.right() + 1
                || r.bottom() > row.bottom() + 1
        });
        if elements.len() < count {
            elements.push(RawElement {
                rect: row,
                kind: PlaceholderKind::RoundedPill,
                dominant_rgb: None,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn replaces_shortcuts_not_their_table_rules_or_an_isolated_dash() {
        let size = (180, 92);
        let bounds = PixelRect {
            x: 4,
            y: 3,
            width: 172,
            height: 86,
        };
        let word = |x, y, width, height| OcrWordBox {
            rect: PixelRect {
                x,
                y,
                width,
                height,
            },
            text_height: height as u32,
        };
        let labels = [
            word(20, 19, 18, 9),
            word(64, 19, 18, 9),
            word(20, 45, 18, 9),
        ];
        for (name, bg, face, ink, bevel) in
            [("light", 255, 241, 48, 198), ("dark", 25, 43, 204, 27)]
        {
            let mut buf = vec![0u8; 180 * 92 * 4];
            let mut fill = |x: usize, y: usize, w: usize, h: usize, v: u8| {
                for j in y..y + h {
                    for i in x..x + w {
                        let k = (j * 180 + i) * 4;
                        buf[k..k + 4].copy_from_slice(&[v, v, v, 255]);
                    }
                }
            };
            fill(0, 0, 180, 92, bg);
            for (x, y) in [(12, 14), (56, 14), (12, 40)] {
                fill(x, y, 34, 18, face);
                fill(x + 2, y + 16, 30, 1, bevel);
                for u in [8, 14, 20] {
                    fill(x + u, y + 5, 2, 9, ink);
                    fill(x + u, y + 5, 5, 2, ink);
                }
            }
            fill(48, 23, 6, 1, ink);
            fill(51, 20, 1, 7, ink);
            fill(4, 35, 172, 1, ink);
            fill(120, 72, 5, 1, ink);
            let source = Pixels::from(buf);
            for words in [&labels[..], &labels[..0]] {
                let result = simplify(
                    &source,
                    size,
                    bounds,
                    SimplifyScope::Region,
                    SimplifyPalette::Auto,
                    2,
                    words,
                    || false,
                )
                .unwrap();
                let mut rects: Vec<_> = result
                    .placeholders
                    .iter()
                    .map(|p| {
                        assert_eq!(p.kind, PlaceholderKind::RoundedPill, "{name}: {p:?}");
                        p.rect
                    })
                    .collect();
                rects.sort_by_key(|r| r.y);
                assert_eq!(
                    rects,
                    [word(12, 14, 78, 18).rect, word(12, 40, 34, 18).rect],
                    "{name}"
                );
                let patch = &result.patches[0];
                let alpha = |x: usize, y: usize| {
                    patch.pixels[((y - bounds.y) * bounds.width + x - bounds.x) * 4 + 3]
                };
                assert!((4..176).all(|x| alpha(x, 35) == 0));
                assert!((120..125).all(|x| alpha(x, 72) == 0));
                assert!(
                    (14..32).all(|y| (12..90).all(|x| alpha(x, y) == 255)),
                    "{name}: residual outline"
                );
                let replay = render_placeholders(
                    &source,
                    size,
                    bounds,
                    SimplifyScope::Region,
                    &result.placeholders,
                )
                .unwrap();
                assert!(patch.pixels[..] == replay[0].pixels[..]);
            }
        }
    }
}
