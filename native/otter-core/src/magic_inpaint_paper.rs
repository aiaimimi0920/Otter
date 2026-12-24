//! Office screenshots with banded rows or scaled and compressed paper.
use super::{contrast, Border, Pattern, Pixel};

#[path = "magic_inpaint_glyph.rs"]
mod glyph;

pub(super) fn pattern(
    rows: &Border<'_>,
    columns: &Border<'_>,
    fallback: Option<Pattern>,
    both_match: bool,
) -> Option<Pattern> {
    if fallback.is_none() || matches!(fallback, Some(Pattern::Columns)) {
        if let Some(paper) = glyph::detect(rows, columns, fallback.is_some()) {
            return Some(Pattern::Glyph(paper));
        }
    }
    if rows.len.min(columns.len) < 12 {
        return None;
    }
    // Matching top and bottom may hide a differently coloured middle row.
    if matches!(fallback, Some(Pattern::Rows)) {
        if let Some(table) = banded_table(rows, columns) {
            return Some(table);
        }
    }
    if both_match {
        return None;
    }
    super::form_pattern(rows, columns, fallback)
        .or_else(|| detect(rows, columns, fallback).map(Pattern::Printed))
}

// Left and right already agree on every row. Require distinct flat bands,
// not a gradient or a few thin horizontal strokes on uniform paper.
fn banded_table(rows: &Border<'_>, columns: &Border<'_>) -> Option<Pattern> {
    let top = rows.sample(0);
    let bottom = rows.sample(rows.len - 1);
    let mut distinct = false;
    let mut start = 0;
    while start < rows.len {
        let fill = rows.sample(start);
        let mut end = start + 1;
        while end < rows.len && rows.sample(end) == fill {
            end += 1;
        }
        if end - start > 4 {
            distinct |= contrast(fill, top) > 1;
        } else if start == 0 || end == rows.len {
            return None;
        }
        start = end;
    }
    if !distinct {
        return None;
    }

    // Backgrounds can differ across the two ends, but a divider must match
    // at all six samples. Never infer strokes from the selected text itself.
    let (mut run, mut ink) = (0, 0);
    for x in 0..columns.len {
        let [a, b] = columns.ends(x);
        if a == [top; 3] && b == [bottom; 3] {
            run = 0;
            continue;
        }
        let rule = a[0];
        run += 1;
        ink += 1;
        if rule[3] != 255
            || rule == top
            || rule == bottom
            || a != [rule; 3]
            || b != a
            || run > 4
            || ink * 5 > columns.len
        {
            return None;
        }
    }
    (ink != 0).then_some(Pattern::Table(top))
}

fn detect(rows: &Border<'_>, columns: &Border<'_>, fallback: Option<Pattern>) -> Option<Pixel> {
    // Never replace a verified gradient or stripe. Only a flat profile can
    // be missing a perpendicular rule from the noisy pair of faces.
    let flat = match fallback {
        Some(Pattern::Rows) => Some(rows),
        Some(Pattern::Columns) => Some(columns),
        Some(_) => return None,
        None => None,
    };
    let paper = if let Some(edge) = flat {
        let first = edge.sample(0);
        if (1..edge.len).any(|k| edge.sample(k) != first) {
            return None;
        }
        first
    } else {
        median_paper(rows, columns)
    };
    let (horizontal, left_right_ink) = rows.print_support(paper)?;
    let (vertical, top_bottom_ink) = columns.print_support(paper)?;
    (horizontal || vertical || (flat.is_none() && (left_right_ink || top_bottom_ink)))
        .then_some(paper)
}

// Equal weight for each side, even for a wide text field. A median estimates
// the paper colour only; each complete face still has to support it.
fn median_paper(rows: &Border<'_>, columns: &Border<'_>) -> Pixel {
    let mut channels = [[0u8; 64]; 3];
    for (axis, edge) in [rows, columns].into_iter().enumerate() {
        for i in 0..16 {
            let k = (2 * i + 1) * edge.len / 32;
            let (a, b) = (edge.sample(k), edge.far(k));
            for c in 0..3 {
                channels[c][32 * axis + i] = a[c];
                channels[c][32 * axis + 16 + i] = b[c];
            }
        }
    }
    let [b, g, r] = channels.map(|mut values| *values.select_nth_unstable(32).1);
    [b, g, r, 255]
}

impl Border<'_> {
    fn ends(&self, k: usize) -> [[Pixel; 3]; 2] {
        let i = self.origin + k * self.step;
        let j = i + self.span * self.across;
        [
            std::array::from_fn(|d| self.at(i - (d + 1) * self.across)),
            std::array::from_fn(|d| self.at(j + d * self.across)),
        ]
    }

    // A real rule has the same width and position at both ends. Ringing and
    // nearby labels typically decay toward the selection or occur on one end.
    fn print_support(&self, paper: Pixel) -> Option<(bool, bool)> {
        // A thin frame can cover all four inner faces. Require paper on
        // the outer row too instead of flooding the field with frame ink.
        let mut off_paper = [0, 0];
        let mut ink = [0, 0];
        let mut outer_ink = [0, 0];
        let (mut run, mut count, mut evidence) = (0, 0, false);
        for k in 0..self.len {
            let ends = self.ends(k);
            let rule = rule_color(ends, paper).is_some();
            for (side, strip) in ends.into_iter().enumerate() {
                if strip.iter().any(|p| p[3] != 255) {
                    return None;
                }
                let d = strip.map(|p| contrast(p, paper));
                off_paper[side] += usize::from(d[0] > 6);
                ink[side] += usize::from(d[0] > 16);
                outer_ink[side] += usize::from(d[2] > 12);
                if off_paper[side] * 2 > self.len
                    || ink[side] * 4 > self.len
                    || outer_ink[side] * 3 > self.len * 2
                {
                    return None;
                }
                // Reject an unmatched solid stroke, but not a glyph that
                // rapidly fades towards the field after downsampling.
                if !rule
                    && (d[0] > 48
                        || (d[0] >= 24 && strip[1..].iter().all(|&p| contrast(p, strip[0]) <= 4)))
                {
                    return None;
                }
                evidence |= d[0] <= 12 && d[1].max(d[2]) >= 48;
            }
            if rule {
                run += 1;
                count += 1;
                if run > 4 || count * 5 > self.len {
                    return None;
                }
            } else {
                run = 0;
            }
        }
        Some((count != 0, evidence))
    }

    pub(super) fn print_sample(&self, k: usize, paper: Pixel) -> Pixel {
        rule_color(self.ends(k), paper).unwrap_or(paper)
    }
}

fn rule_color([a, b]: [[Pixel; 3]; 2], paper: Pixel) -> Option<Pixel> {
    let strength = contrast(a[0], paper).min(contrast(b[0], paper));
    if strength < 10 {
        return None;
    }
    let tolerance = (strength / 3).clamp(3, 20);
    let mid = std::array::from_fn(|c| u8::midpoint(a[0][c], b[0][c]));
    a.into_iter()
        .chain(b)
        .all(|p| contrast(p, mid) <= tolerance)
        .then_some(mid)
}

#[cfg(test)]
mod tests {
    use super::super::super::{composite_patch, inpaint_region, MaskShape};
    use super::super::{InpaintEngine, Pixel, PixelRect, Pixels, Plan};

    #[test]
    fn opaque_shortcut_checks_every_alpha_in_full_blocks_and_row_tails() {
        for width in 16..24 {
            let target = PixelRect {
                x: 3,
                y: 3,
                width,
                height: 12,
            };
            let stride = width + 6;
            let rect = target.padded(3, (stride, 18));
            let mut src = [15, 25, 35, 255].repeat(stride * 18);
            let plan = Plan::detect(&src, stride, rect, target, InpaintEngine::Auto).unwrap();
            assert!(plan.direct(&|| false).unwrap().is_some(), "width={width}");
            for x in 0..width {
                let i = ((target.bottom() - 1) * stride + target.x + x) * 4 + 3;
                src[i] = 254;
                let plan = Plan::detect(&src, stride, rect, target, InpaintEngine::Auto).unwrap();
                assert!(
                    plan.direct(&|| false).unwrap().is_none(),
                    "width={width} x={x}"
                );
                src[i] = 255;
            }
        }
    }

    #[test]
    fn banded_tables_keep_row_fills_and_only_continuous_dividers() {
        let target = PixelRect {
            x: 3,
            y: 3,
            width: 64,
            height: 42,
        };
        let white = [255; 4];
        let blue = [255, 241, 230, 255];
        let header = [118, 69, 24, 255];
        let rule = [191, 177, 164, 255];
        for (case, fills, bridge) in [
            ("alternating", [white, blue, white], true),
            ("header", [header, white, blue], true),
            ("dark", [header, [65, 45, 28, 255], header], true),
            ("offset", [header, white, blue], false),
            ("stub", [white, blue, white], false),
            ("wide", [header, white, blue], false),
            ("alpha", [white, blue, white], false),
            ("manual", [header, white, blue], false),
            ("gradient", [header, white, blue], false),
        ] {
            let mut src = Vec::new();
            let mut expected = Vec::new();
            for y in 0..48 {
                let row = match (case, y) {
                    ("gradient", _) => [y as u8, 80, 87, 255],
                    (_, 15 | 31) => rule,
                    _ => fills[y / 16],
                };
                for x in 0..70 {
                    let inside = (3..67).contains(&x) && (3..45).contains(&y);
                    let divider = match case {
                        "offset" if y >= 45 => x == 21,
                        "stub" if y == 0 => false,
                        "wide" => (20..25).contains(&x),
                        _ => x == 20 || (45..47).contains(&x),
                    };
                    let p = if case == "alpha" && y == 47 && x == 20 {
                        [0; 4]
                    } else if divider {
                        rule
                    } else {
                        row
                    };
                    src.extend(if inside { [90, 65, 88, 255] } else { p });
                    expected.extend(if inside && !bridge { row } else { p });
                }
            }
            let engine = if case == "manual" {
                InpaintEngine::UiGradient
            } else {
                InpaintEngine::Auto
            };
            let patch = inpaint_region(
                &Pixels::from(src.clone()),
                (70, 48),
                &MaskShape::Rect(target),
                engine,
                || false,
            )
            .unwrap();
            composite_patch(&mut src, 70, &patch);
            let wrong = src
                .chunks_exact(4)
                .zip(expected.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(wrong, 0, "{case}");
            assert!(!patch.used_fmm, "{case}");
        }
    }

    #[test]
    fn noisy_borders_must_not_flood_frames_or_bridge_unsupported_strokes() {
        let target = PixelRect {
            x: 3,
            y: 3,
            width: 64,
            height: 32,
        };
        let rect = target.padded(3, (70, 38));
        for case in [
            "frame",
            "offset",
            "partial",
            "transparent",
            "broad",
            "plain",
            "grid",
        ] {
            let mut bytes = Vec::new();
            for y in 0..38 {
                for x in 0..70 {
                    let frame = matches!(x, 2 | 67) || matches!(y, 2 | 35);
                    let shade = match case {
                        "frame" => frame,
                        "plain" => false,
                        "offset" if x >= 67 => y == 16,
                        "partial" if x == 69 => false,
                        "broad" => (12..18).contains(&y),
                        _ => y == 15,
                    };
                    let tone = if shade { 110 } else { 205 } + ((3 * x + y) % 5) as u8;
                    bytes.extend(if case == "transparent" && x == 0 && y == 18 {
                        [0; 4]
                    } else {
                        [tone, tone, tone, 255]
                    });
                }
            }
            let plan = Plan::detect(&bytes, 70, rect, target, InpaintEngine::Auto);
            assert_eq!(plan.is_some(), case == "grid", "{case}");
        }
    }

    #[test]
    fn flat_direction_only_yields_to_a_supported_perpendicular_rule() {
        let target = PixelRect {
            x: 3,
            y: 3,
            width: 64,
            height: 32,
        };
        let rect = target.padded(3, (70, 38));
        for stripe in [false, true] {
            let mut bytes = vec![255; 70 * 38 * 4];
            for x in 0..70 {
                let i = (15 * 70 + x) * 4;
                bytes[i..i + 3].fill(143 + 2 * (x % 5) as u8);
            }
            if stripe {
                for y in 0..38 {
                    let i = (y * 70 + 21) * 4;
                    bytes[i..i + 9 * 4].fill(100);
                    for pixel in bytes[i..i + 9 * 4].chunks_exact_mut(4) {
                        pixel[3] = 255;
                    }
                }
            }
            for y in 3..35 {
                bytes[(y * 70 + 3) * 4..(y * 70 + 67) * 4]
                    .chunks_exact_mut(4)
                    .for_each(|p| p[..3].fill(0));
            }
            let plan = Plan::detect(&bytes, 70, rect, target, InpaintEngine::Auto).unwrap();
            let patch = plan.direct(&|| false).unwrap().unwrap();
            composite_patch(&mut bytes, 70, &patch);
            let sample = |x: usize, y: usize| bytes[(y * 70 + x) * 4];
            if stripe {
                assert_eq!(sample(21, 15), 100);
                assert_eq!(sample(29, 15), 100);
                assert_eq!(sample(30, 15), 255);
            } else {
                assert_eq!(sample(21, 15), 147);
                assert_eq!(sample(21, 14), 255);
            }
        }
    }

    #[test]
    fn noisy_paper_keeps_antialiased_rules_but_not_neighboring_glyphs() {
        let target = PixelRect {
            x: 8,
            y: 8,
            width: 132,
            height: 40,
        };
        for (paper, sign) in [(242i16, -1i16), (35, 1)] {
            for grid in [false, true] {
                let mut src = Vec::new();
                let mut expected = Vec::new();
                let gray = |v: i16| -> Pixel { [v as u8, v as u8, v as u8, 255] };
                for y in 0..56 {
                    for x in 0..148 {
                        let inside = (8..140).contains(&x) && (8..48).contains(&y);
                        let shade = if grid && x == 81 {
                            96
                        } else if grid && y == 36 {
                            65
                        } else if grid && y == 35 {
                            15
                        } else {
                            0
                        };
                        let value = paper + sign * shade;
                        let glyph =
                            (x == 5 && (14..25).contains(&y)) || (y == 6 && (29..54).contains(&x));
                        let ringing = (x * 7 + y * 3) % 5;
                        let p = if inside {
                            gray(128)
                        } else if glyph {
                            gray(paper + sign * 165)
                        } else {
                            gray(value + ringing as i16 - 2)
                        };
                        src.extend(p);
                        expected.extend(if inside { gray(value) } else { p });
                    }
                }
                let patch = inpaint_region(
                    &Pixels::from(src.clone()),
                    (148, 56),
                    &MaskShape::Rect(target),
                    InpaintEngine::Auto,
                    || false,
                )
                .unwrap();
                composite_patch(&mut src, 148, &patch);
                for (i, (actual, wanted)) in src
                    .chunks_exact(4)
                    .zip(expected.chunks_exact(4))
                    .enumerate()
                {
                    let inside = (8..140).contains(&(i % 148)) && (8..48).contains(&(i / 148));
                    if inside {
                        assert!(
                            actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(*b) <= 2),
                            "{paper} {grid} ({},{}): {actual:?} vs {wanted:?}",
                            i % 148,
                            i / 148
                        );
                    } else {
                        assert_eq!(actual, wanted);
                    }
                }
                assert!(!patch.used_fmm);
            }
        }
    }
}
