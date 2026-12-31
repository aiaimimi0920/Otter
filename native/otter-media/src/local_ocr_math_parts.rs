//! Split a single line of normalized ink into tight, half-open glyph bounds.
//! Rows of the same symbol (e.g. ± or =) stay together; the caller handles
//! fraction tiers and any spanning radical bar. The mask is read-only.

type Bounds = [usize; 4];
const INK: u8 = 120;
const STRONG: u8 = 170;
const MAX_GLYPHS: usize = 256;

pub(super) fn split(mask: &[u8], width: usize, height: usize) -> Option<Vec<Bounds>> {
    if !(1..=8192).contains(&width)
        || !(1..=512).contains(&height)
        || width.checked_mul(height)? != mask.len()
        || mask.len() > 1024 * 1024
    {
        return None;
    }
    let line = Line { mask, width };
    let mut out: Vec<Bounds> = Vec::new();
    for x in 0..width {
        let mut rows = (0..height).filter(|&y| line.pixel(x, y) >= INK);
        let Some(top) = rows.next() else { continue };
        let bottom = rows.next_back().unwrap_or(top) + 1;
        if let Some(bounds) = out.last_mut() {
            if bounds[2] == x && !line.seam(x, height, bounds[0]) {
                bounds[1] = bounds[1].min(top);
                bounds[2] = x + 1;
                bounds[3] = bounds[3].max(bottom);
                continue;
            }
        }
        if out.len() == MAX_GLYPHS {
            return None;
        }
        out.push([x, top, x + 1, bottom]);
    }
    (!out.is_empty()).then_some(out)
}

struct Line<'a> {
    mask: &'a [u8],
    width: usize,
}

impl Line<'_> {
    fn pixel(&self, x: usize, y: usize) -> u8 {
        self.mask[y * self.width + x]
    }

    // Neighbouring columns can be occupied without the two glyphs touching.
    // A weak serif contact can also bleed into the neighbouring row. Even
    // then, cut only across a valley where neither column has a solid stroke.
    fn seam(&self, x: usize, height: usize, left: usize) -> bool {
        let mut contact = None;
        let mut diagonal = false;
        for y in 0..height {
            let a = self.pixel(x - 1, y);
            if a < INK {
                continue;
            }
            if (y > 0 && self.pixel(x, y - 1) >= INK)
                || (y + 1 < height && self.pixel(x, y + 1) >= INK)
            {
                diagonal = true;
            }
            let b = self.pixel(x, y);
            if b >= INK {
                if contact.is_some() || a.min(b) >= STRONG {
                    return false;
                }
                contact = Some(y);
            }
        }
        let Some(row) = contact else {
            return !diagonal && !self.steep_stroke(x, height);
        };
        if x - left < 2 || x + 1 >= self.width {
            return false;
        }
        // A faint staircase has one shared pixel and continues in opposite
        // directions on either side. It is not a valley between two bodies.
        if row > 0 && row + 1 < height {
            let across = |a, b| self.pixel(x - 1, a) >= INK && self.pixel(x, b) >= INK;
            if across(row - 1, row + 1) || across(row + 1, row - 1) {
                return false;
            }
        }
        // Do not detach a one-pixel serif just because an unrelated glyph
        // starts two rows away in the next column.
        if !(0..height).any(|y| y != row && self.pixel(x, y) >= INK) && self.pixel(x + 1, row) < INK
        {
            return false;
        }
        if diagonal && (0..height).any(|y| self.pixel(x - 1, y).max(self.pixel(x, y)) >= STRONG) {
            return false;
        }
        let body =
            |column| (0..height).any(|y| y.abs_diff(row) >= 2 && self.pixel(column, y) >= INK);
        (left.max(x.saturating_sub(3))..x).any(body) && (body(x) || body(x + 1))
    }

    // Thin steep lines (notably a small radical) may cross a column every
    // two rows. Require actual antialiasing in the intervening row rather
    // than joining all marks within a two-pixel radius.
    fn steep_stroke(&self, x: usize, height: usize) -> bool {
        let left = |y| self.pixel(x - 1, y);
        let right = |y| self.pixel(x, y);
        (0..height.saturating_sub(2)).any(|y| {
            left(y + 1).max(right(y + 1)) >= INK * 2 / 3
                && ((left(y) >= INK && right(y + 2) >= INK)
                    || (right(y) >= INK && left(y + 2) >= INK))
        })
    }
}

// A touching pair can have no empty column at all. Consider only a few
// low-coverage seams; both sides still need independent optical verification.
pub(super) fn cuts(mask: &[u8], width: usize, height: usize) -> Vec<usize> {
    let mut valleys = Vec::new();
    if width >= 8 && height >= 6 && width * 4 >= height * 3 {
        let line = Line { mask, width };
        for x in 4..=width - 4 {
            let bridge: usize = (0..height)
                .map(|y| usize::from(line.pixel(x - 1, y).min(line.pixel(x, y))))
                .sum();
            if bridge <= 255 * (height / 6).max(2) {
                valleys.push((bridge, x));
            }
        }
    }
    valleys.sort_unstable();
    valleys.into_iter().take(3).map(|(_, x)| x).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(rows: &[&str]) -> Option<Vec<Bounds>> {
        let mask: Vec<_> = rows
            .iter()
            .flat_map(|row| row.bytes())
            .map(|c| match c {
                b'#' => 255,
                b'~' => 150,
                b':' => 100,
                _ => 0,
            })
            .collect();
        split(&mask, rows[0].len(), rows.len())
    }

    #[test]
    fn tight_bounds_separate_adjacent_glyphs_and_weak_serif_contacts() {
        for (case, rows, expected) in [
            (
                "no shared strokes",
                ["###..", "##...", "##...", "##.##", "##.##"],
                [[0, 0, 3, 5], [3, 3, 5, 5]],
            ),
            (
                "touching serifs",
                ["##..###", ".#...#.", ".#...#.", ".##..#.", "###~###"],
                [[0, 0, 4, 5], [4, 0, 7, 5]],
            ),
            (
                "two weak columns with diagonal bleed",
                ["##...##", "##...##", "###~~##", "##..~##", "###~.##"],
                [[0, 0, 4, 5], [4, 0, 7, 5]],
            ),
        ] {
            assert_eq!(glyphs(&rows).as_deref(), Some(&expected[..]), "{case}");
        }
    }

    #[test]
    fn steep_strokes_require_ink_between_steps() {
        assert_eq!(
            glyphs(&["....#", "...~~", "...~.", "..~~.", "..~..", ".~~..", ".~...", "~~..."]),
            Some(vec![[0, 0, 5, 8]])
        );
        assert_eq!(
            glyphs(&["##..##", "##..##", "##....", "##....", "###~.."]),
            Some(vec![[0, 0, 4, 5], [4, 0, 6, 2]])
        );
        for rows in [
            ["...#", "...:", "..#.", "..:.", ".#..", ".:..", "#..."],
            ["#...", ":...", ".#..", ".:..", "..#.", "..:.", "...#"],
        ] {
            assert_eq!(glyphs(&rows), Some(vec![[0, 0, 4, 7]]));
        }
        assert_eq!(
            glyphs(&["##..", "....", "..##"]),
            Some(vec![[0, 0, 2, 1], [2, 2, 4, 3]])
        );
    }

    #[test]
    fn stacked_marks_diagonals_and_bars_remain_whole() {
        for (case, rows) in [
            ("=", ["#####", ".....", ".....", ".....", "#####"]),
            ("±", ["..#..", "#####", "..#..", ".....", "#####"]),
            ("≠", ["....#", "#####", "..#..", "#####", "#...."]),
            ("≥", ["##...", "..###", "##...", ".....", "#####"]),
            ("/", ["....#", "...#.", "..#..", ".#...", "#...."]),
        ] {
            assert_eq!(glyphs(&rows), Some(vec![[0, 0, 5, 5]]), "{case}");
        }
        assert_eq!(glyphs(&[".##~##."]), Some(vec![[1, 0, 6, 1]]));
    }

    #[test]
    fn invalid_empty_or_excessive_masks_are_rejected_without_partial_results() {
        assert!(split(&[], 0, 0).is_none());
        assert!(split(&[255], usize::MAX, 2).is_none());
        assert!(split(&[255], 2, 1).is_none());
        assert!(split(&[0; 4], 2, 2).is_none());
        let noisy = [255, 0].repeat(MAX_GLYPHS + 1);
        assert!(split(&noisy, noisy.len(), 1).is_none());
    }
}
