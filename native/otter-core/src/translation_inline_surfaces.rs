//! Find flat inline code backgrounds in a single OCR line, not arbitrary UI shapes.
use super::{color, PixelRect, Rgb, INK_DISTANCE};

struct Line<'a> {
    source: &'a [u8],
    stride: usize,
    rect: PixelRect,
    paper: Rgb,
}

impl Line<'_> {
    fn pixel(&self, x: usize, y: usize) -> Option<Rgb> {
        let i = ((self.rect.y + y) * self.stride + self.rect.x + x) * 4;
        (self.source[i + 3] == 255).then(|| color::straight(&self.source[i..i + 4]))
    }

    // A flat run alone can be an underline. Require two solid sides, matching
    // lower fill, exposed paper on both sides and repeated interior fill + ink.
    fn enclosed(&self, run: PixelRect, face: Rgb) -> Option<PixelRect> {
        let (l, r, t) = (run.x, run.right(), run.y);
        for b in (self.rect.height.saturating_sub(5)..=self.rect.height).rev() {
            if b < t + 7 || !(l + 2..r - 2).all(|x| self.pixel(x, b - 1) == Some(face)) {
                continue;
            }
            // One faint subpixel on an otherwise solid rail is not a rounded edge.
            let rail = |&x: &usize| {
                let mut weak = 0;
                (t..b).all(|y| match self.pixel(x, y) {
                    Some(rgb) if rgb == face => true,
                    Some(rgb) if y + 1 < b && color::ink_distance(rgb, face) < INK_DISTANCE => {
                        weak += 1;
                        weak <= 1
                    }
                    _ => false,
                })
            };
            let Some(left) = (l..l + 3).find(rail) else {
                continue;
            };
            let Some(right) = (r - 3..r).rev().find(rail) else {
                continue;
            };
            let gutter = |x| (t..b).all(|y| self.pixel(x, y) == Some(self.paper));
            if !(l.saturating_sub(5)..l).any(gutter)
                || !(r..(r + 5).min(self.rect.width)).any(gutter)
            {
                continue;
            }
            let mut fill = 0;
            let mut ink = 0;
            for y in t + 1..b - 1 {
                for x in left..=right {
                    let rgb = self.pixel(x, y)?;
                    fill += usize::from(rgb == face);
                    ink += usize::from(
                        color::ink_distance(rgb, face) >= 4 * INK_DISTANCE
                            && color::ink_distance(rgb, self.paper) >= 4 * INK_DISTANCE,
                    );
                }
            }
            let width = right + 1 - left;
            if fill * 2 >= width * (b - t - 2) && ink >= 3 {
                return Some(PixelRect {
                    x: left,
                    y: t,
                    width,
                    height: b - t,
                });
            }
        }
        None
    }

    fn paint(&self, core: PixelRect, face: Rgb, out: &mut [u8]) {
        // Rebuild the interior even for very faint glyphs. Only keep the outer
        // fringe while its colour stays between paper and face, up to the first gap.
        for y in core.y.saturating_sub(1)..(core.bottom() + 1).min(self.rect.height) {
            let mut mark = |x: usize, rgb: Rgb| {
                let i = (y * self.rect.width + x) * 4;
                out[i..i + 3].copy_from_slice(&rgb);
                out[i + 3] = 1;
            };
            let fringe = |x| {
                self.pixel(x, y).filter(|&rgb| {
                    rgb != self.paper
                        && color::ink_distance(rgb, self.paper) + color::ink_distance(rgb, face)
                            == color::ink_distance(self.paper, face)
                })
            };
            for x in core.x..core.right() {
                if (core.y..core.bottom()).contains(&y) {
                    mark(x, face);
                } else if let Some(rgb) = fringe(x) {
                    mark(x, rgb);
                }
            }
            for x in (core.x.saturating_sub(4)..core.x).rev() {
                let Some(rgb) = fringe(x) else { break };
                mark(x, rgb);
            }
            for x in core.right()..(core.right() + 4).min(self.rect.width) {
                let Some(rgb) = fringe(x) else { break };
                mark(x, rgb);
            }
        }
    }
}

/// Reuse the unencoded patch's spare alpha byte as a temporary background tag.
pub(super) fn seed(source: &[u8], stride: usize, rect: PixelRect, paper: Rgb, out: &mut [u8]) {
    if !(10..=52).contains(&rect.height) || rect.width < 24 {
        return;
    }
    let line = Line {
        source,
        stride,
        rect,
        paper,
    };
    for y in 0..6 {
        let mut x = 0;
        while x < rect.width {
            let start = x;
            x += 1;
            let Some(face) = line.pixel(start, y) else {
                continue;
            };
            while x < rect.width && line.pixel(x, y) == Some(face) {
                x += 1;
            }
            let width = x - start;
            if width < 12
                || !(INK_DISTANCE..=7 * 64).contains(&color::ink_distance(face, paper))
                || out[(y * rect.width + start + width / 2) * 4 + 3] != 0
            {
                continue;
            }
            let run = PixelRect {
                x: start,
                y,
                width,
                height: 1,
            };
            if let Some(core) = line.enclosed(run, face) {
                line.paint(core, face, out);
            }
        }
    }
}
