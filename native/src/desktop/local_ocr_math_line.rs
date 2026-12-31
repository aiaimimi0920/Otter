//! Reconstruct a single printed row using the positions of the marks, not a
//! dictionary of equations. Ambiguous segmentation leaves the OCR row intact.
use super::{glyph, parts, Mask};

#[derive(Clone, Copy)]
struct Mark {
    c: char,
    bounds: [usize; 4],
}

impl Mark {
    fn raised_over(self, base: Self) -> bool {
        let [_, top, _, bottom] = base.bounds;
        let height = bottom - top;
        // The ascender of b (or the top of a parenthesis) can be level with
        // a superscript. A smaller digit with a clearly raised baseline is
        // still a power. Same-baseline digits must never become exponents.
        let [_, t, _, b] = self.bounds;
        let small_digit = self.c.is_ascii_digit() && (b - t) * 4 <= height * 3 && t <= top + 1;
        (t + 2 <= top || small_digit) && b + (height * 3).div_ceil(10) <= bottom
    }
}

impl Mask {
    // Only retry an unread component. Use the original baseline coordinates
    // for both halves so a raised digit is not flattened into an operand.
    fn touching_pair(
        &self,
        [left, top, _, _]: [usize; 4],
        budget: &mut usize,
    ) -> Option<[Mark; 2]> {
        let read = |l, r| {
            let mut rows = (0..self.h).filter(|&y| (l..r).any(|x| self.ink(x, y)));
            let t = rows.next()?;
            let b = rows.next_back()? + 1;
            let piece = self.region([l, t, r, b]);
            let c =
                glyph::classify(&piece.data, piece.w, piece.h).filter(|c| c.is_alphanumeric())?;
            Some(Mark {
                c,
                bounds: [left + l, top + t, left + r, top + b],
            })
        };
        let mut found: Option<[Mark; 2]> = None;
        for x in parts::cuts(&self.data, self.w, self.h) {
            *budget = budget.checked_sub(2)?;
            let Some(a) = read(0, x) else { continue };
            let Some(b) = read(x, self.w) else { continue };
            if let Some([prev, next]) = found {
                if (prev.c, next.c) != (a.c, b.c) {
                    return None;
                }
            } else {
                found = Some([a, b]);
            }
        }
        found
    }

    // A radical's overbar connects glyphs that should be segmented separately.
    // Remove it from the scratch mask only; verify the radical below before use.
    fn overbar(&mut self) -> Option<(usize, usize)> {
        for y in 0..self.h.div_ceil(4) {
            let mut x = 0;
            while x < self.w {
                if !self.ink(x, y) {
                    x += 1;
                    continue;
                }
                let left = x;
                while x < self.w && self.ink(x, y) {
                    x += 1;
                }
                if x - left >= (self.h * 4 / 5).max(12) && left >= 3 {
                    self.data[y * self.w + left..y * self.w + x].fill(0);
                    return Some((left, x));
                }
            }
        }
        None
    }

    pub(super) fn line(mut self, budget: &mut usize) -> Option<String> {
        let bar = self.overbar();
        let boxes = parts::split(&self.data, self.w, self.h)?;
        *budget = budget.checked_sub(boxes.len())?;
        let mut marks = Vec::with_capacity(boxes.len());
        for bounds in boxes {
            let piece = self.region(bounds);
            let Some(c) = glyph::classify(&piece.data, piece.w, piece.h) else {
                marks.extend(piece.touching_pair(bounds, budget)?);
                continue;
            };
            marks.push(Mark {
                c: if c == '-' { '−' } else { c },
                bounds,
            });
        }
        if let Some((left, right)) = bar {
            let i = marks.iter().position(|m| {
                let [l, _, r, _] = m.bounds;
                m.c == '√' && left >= r - (r - l).div_ceil(3) && left <= r + 2
            })?;
            let n = marks
                .iter()
                .take_while(|m| m.bounds[2] <= right + 2)
                .count();
            if n <= i + 1 || marks[i + 1].bounds[0] + 2 < left {
                return None;
            }
            if marks[i + 1].c != '(' {
                marks.insert(
                    n,
                    Mark {
                        c: ')',
                        bounds: marks[n - 1].bounds,
                    },
                );
                marks.insert(
                    i + 1,
                    Mark {
                        c: '(',
                        bounds: marks[i].bounds,
                    },
                );
            }
        }
        render(&marks, true)
    }
}

const SUPERSCRIPTS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];

fn render(marks: &[Mark], allow_exponent: bool) -> Option<String> {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut operand = false;
    for (i, &mark) in marks.iter().enumerate() {
        let c = mark.c;
        if operand && i > 0 {
            let base = marks[i - 1];
            if mark.raised_over(base) {
                if let Some(digit) = c.to_digit(10) {
                    out.push(SUPERSCRIPTS[digit as usize]);
                    continue;
                }
                // A compound exponent must be raised as a whole, including
                // descenders. Never absorb a following baseline-level term.
                if allow_exponent
                    && base.c.is_alphabetic()
                    && i + 1 < marks.len()
                    && marks[i..].iter().all(|&m| m.raised_over(base))
                {
                    let exponent = render(&marks[i..], false)?;
                    out.push_str(&format!("^{{{exponent}}}"));
                    break;
                }
            }
        }
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth = depth.checked_sub(1)?;
        }
        let binary =
            matches!(c, '=' | '+' | '≠' | '±' | '≥' | '≤' | '/' | '×' | '÷') || c == '−' && operand;
        if binary && !operand {
            return None;
        }
        let pad = binary && (allow_exponent || depth == 0);
        if pad {
            out.push(' ');
        }
        out.push(c);
        if pad {
            out.push(' ');
        }
        operand = c.is_alphanumeric() || c == ')';
    }
    // The left side of a display may end immediately before a fraction.
    (depth == 0 && (operand || out.ends_with(" = "))).then(|| out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ocr_math_line_uses_relative_height_and_rejects_unbalanced_print() {
        let m = |c, t, b| Mark {
            c,
            bounds: [0, t, 8, b],
        };
        let x = m('x', 9, 18);
        for (second, want) in [(m('2', 1, 11), "x²"), (m('2', 6, 18), "x2")] {
            assert_eq!(render(&[x, second], true).as_deref(), Some(want));
        }
        let tall = m('b', 5, 23);
        for (digit, want) in [(m('2', 4, 16), "b²"), (m('2', 10, 23), "b2")] {
            assert_eq!(render(&[tall, digit], true).as_deref(), Some(want));
        }
        assert_eq!(render(&[m('(', 4, 20), x], true), None);
        assert_eq!(
            render(&[x, m('−', 3, 4), m('y', 1, 10)], true).as_deref(),
            Some("x^{−y}")
        );
    }
}
