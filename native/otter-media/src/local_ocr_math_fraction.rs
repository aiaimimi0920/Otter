//! Locate the separating rule before bridging gaps in a stacked expression.
//! A nearby baseline glyph belongs to the next term, not the denominator.
use super::*;

impl Mask {
    fn fraction(&self) -> Option<[usize; 4]> {
        // Keep even one blank column as a potential cut. The rule itself
        // connects the two tiers, but may be shorter than either one.
        let mut bands = Vec::<[usize; 4]>::new();
        for x in 0..self.w {
            let mut ys = (0..self.h).filter(|&y| self.ink(x, y));
            let Some(t) = ys.next() else { continue };
            let b = ys.next_back().unwrap_or(t) + 1;
            if let Some(last) = bands.last_mut().filter(|g| g[2] == x) {
                last[1] = last[1].min(t);
                last[2] = x + 1;
                last[3] = last[3].max(b);
            } else {
                bands.push([x, t, x + 1, b]);
            }
        }
        let height = bands.iter().map(|g| g[3]).max()? - bands.iter().map(|g| g[1]).min()?;
        let mut found = None;
        for (i, &[left, top, right, bottom]) in bands.iter().enumerate() {
            let h = bottom - top;
            if h < 15 || h * 5 < height * 4 || right - left < h / 3 {
                continue;
            }
            let blank = |y| !(left..right).any(|x| self.ink(x, y));
            for t in top + h / 3..bottom - h / 3 {
                if !blank(t - 1) {
                    continue;
                }
                let Some(a) = (left..right).find(|&x| self.ink(x, t)) else {
                    continue;
                };
                let z = (a..right).find(|&x| !self.ink(x, t)).unwrap_or(right);
                if z - a < h / 3 || (z..right).any(|x| self.ink(x, t)) {
                    continue;
                }
                let mut b = t + 1;
                while b < bottom && (a..z).all(|x| self.ink(x, b)) {
                    b += 1;
                }
                // A radical's overbar or the crossbar of a digit touches
                // the rest of its glyph. A fraction has air on both sides.
                if b - t > h / 6 || b == bottom || !blank(b) {
                    continue;
                }

                let gap = (h / 10).clamp(2, 7);
                let detached = |g: &[usize; 4]| g[3] < t || g[1] > b;
                let (mut l, mut r) = (left, right);
                for g in bands[..i].iter().rev() {
                    if l - g[2] > gap || !detached(g) {
                        break;
                    }
                    l = g[0];
                }
                for g in &bands[i + 1..] {
                    if g[0] - r > gap || !detached(g) {
                        break;
                    }
                    r = g[2];
                }
                // Both tiers must independently support the same axis, not
                // just contain some ink somewhere above and below a minus.
                let centered = |start, end| {
                    let mut xs = (l..r).filter(|&x| (start..end).any(|y| self.ink(x, y)));
                    let Some(first) = xs.next() else { return false };
                    let last = xs.next_back().unwrap_or(first);
                    (first + last + 1).abs_diff(a + z) <= ((z - a) / 3).max(4)
                };
                if (z - a) * 4 < r - l || !centered(0, t) || !centered(b, self.h) {
                    continue;
                }
                if found.replace([l, t, r, b]).is_some() {
                    return None;
                }
            }
        }
        found
    }

    pub(super) fn display(&self, budget: &mut usize) -> Option<String> {
        let [l, t, r, b] = self.fraction()?;
        let mut out = Vec::new();
        let side = |a: usize, b: usize| (a..b).any(|x| (0..self.h).any(|y| self.ink(x, y)));
        if side(0, l) {
            out.push(self.region([0, 0, l, self.h]).line(budget)?);
        }
        let num = self.region([l, 0, r, t]).line(budget)?;
        let den = self.region([l, b, r, self.h]).line(budget)?;
        out.push(format!(r"\frac{{{num}}}{{{den}}}"));
        if side(r, self.w) {
            out.push(self.region([r, 0, self.w, self.h]).line(budget)?);
        }
        Some(out.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(boxes: &[[usize; 4]]) -> Mask {
        let mut m = Mask {
            data: vec![0; 80 * 36],
            w: 80,
            h: 36,
        };
        for &[l, t, r, b] in boxes {
            for y in t..b {
                m.data[y * m.w + l..y * m.w + r].fill(255);
            }
        }
        m
    }

    #[test]
    fn stacked_tiers_exclude_the_next_term_even_with_one_blank_column() {
        for (name, l, r) in [("full rule", 10, 40), ("short rule", 19, 31)] {
            let m = mask(&[
                [23, 3, 27, 14],
                [l, 17, r, 19],
                [10, 24, 15, 33],
                [17, 23, 23, 33],
                [22, 21, 40, 23],
                [27, 25, 40, 33],
                [41, 15, 47, 24],
                [49, 2, 76, 16],
            ]);
            assert_eq!(m.fraction(), Some([10, 17, 40, 19]), "{name}");
        }
    }

    #[test]
    fn reject_attached_crossbars_and_ambiguous_stacks() {
        let attached = mask(&[[12, 2, 16, 34], [4, 17, 28, 19], [19, 24, 26, 34]]);
        assert_eq!(attached.fraction(), None);
        let pair = mask(&[
            [9, 2, 15, 13],
            [2, 17, 22, 19],
            [8, 23, 16, 34],
            [49, 2, 55, 13],
            [42, 17, 62, 19],
            [48, 23, 56, 34],
        ]);
        assert_eq!(pair.fraction(), None);
    }
}
