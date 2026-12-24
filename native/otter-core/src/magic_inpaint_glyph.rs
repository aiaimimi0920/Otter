//! Narrow text edits with adjacent ink on both sides of the selection.
use super::{contrast, rule_color, Border, Pixel};

// Use only the three pixels of padding already validated by Plan::detect.
// A single character rarely has a clean gutter on either side, so estimate
// the background from the space above it and independently check below it.
pub(super) fn detect(
    rows: &Border<'_>,
    columns: &Border<'_>,
    matched_columns: bool,
) -> Option<Pixel> {
    let (w, h) = (columns.len, rows.len);
    if !(4..=32).contains(&w) || !(8..=48).contains(&h) || w * 2 > h * 3 {
        return None;
    }
    // Never flatten a confirmed vertical profile. A flat one may only be
    // missing an underline, not an arbitrary stroke between two digits.
    let paper = if matched_columns {
        let first = columns.sample(0);
        if !(h * 3 / 4..h).any(|y| rule_color(rows.ends(y), first).is_some())
            || (0..w).any(|x| columns.sample(x) != first || columns.ends(x)[0][2][3] != 255)
        {
            return None;
        }
        first
    } else {
        paper_above(columns)?
    };
    let mut clear = false;
    for d in 0..3 {
        let mut near = 0;
        let mut peak = 0;
        for x in 0..w {
            let p = columns.ends(x)[1][d];
            if p[3] != 255 {
                return None;
            }
            let delta = contrast(p, paper);
            // A slash or comma can graze one corner of the lower strip.
            // Allow mild fringe only at the ends, never across the field.
            if (x != 0 && x + 1 != w) || delta > 64 {
                peak = peak.max(delta);
            }
            near += usize::from(delta <= 16);
        }
        if peak <= 36 && near * 3 >= w * 2 {
            clear = true;
        } else {
            // A line just outside the box must not tint the fill. Verify
            // that it spans the full width and both padded corners.
            let ends = rows.ends(h + d);
            let color = rule_color(ends, paper)?;
            if ends.iter().flatten().any(|p| p[3] != 255)
                || (0..w).any(|x| contrast(columns.ends(x)[1][d], color) > 28)
            {
                return None;
            }
        }
    }
    if !clear {
        return None;
    }
    let (mut strokes, mut rules) = (0, 0);
    for y in 0..h {
        let ends = rows.ends(y);
        if ends.iter().flatten().any(|p| p[3] != 255) {
            return None;
        }
        if rule_color(ends, paper).is_some() {
            rules += 1;
            if rules > 3 || rules * 4 > h {
                return None;
            }
        } else if ends.iter().any(|strip| {
            let d = strip.map(|p| contrast(p, paper));
            let peak = d[0].max(d[1]).max(d[2]);
            peak >= 48 && peak - d[0].min(d[1]).min(d[2]) >= 20
        }) {
            strokes += 1;
        }
    }
    // A date separator may contribute just one row of ink.
    (strokes != 0).then_some(paper)
}

fn paper_above(columns: &Border<'_>) -> Option<Pixel> {
    let mut channels = [[0; 3 * 32]; 3];
    for x in 0..columns.len {
        for (d, p) in columns.ends(x)[0].into_iter().enumerate() {
            if p[3] != 255 {
                return None;
            }
            for c in 0..3 {
                channels[c][3 * x + d] = p[c];
            }
        }
    }
    let n = 3 * columns.len;
    let [b, g, r] = channels.map(|mut v| *v[..n].select_nth_unstable(n / 2).1);
    let paper = [b, g, r, 255];
    let mut near = 0;
    for x in 0..columns.len {
        for p in columns.ends(x)[0] {
            let delta = contrast(p, paper);
            if delta > 36 {
                return None;
            }
            near += usize::from(delta <= 16);
        }
    }
    (near * 3 >= n * 2).then_some(paper)
}

#[cfg(test)]
mod tests {
    use super::super::super::super::{composite_patch, inpaint_region, MaskShape};
    use super::super::super::{InpaintEngine, PixelRect, Pixels};
    use super::super::super::{Pattern, Plan};

    #[test]
    fn glyph_fill_needs_clear_paper_and_never_overrides_a_divider() {
        let target = PixelRect {
            x: 3,
            y: 3,
            width: 9,
            height: 14,
        };
        let rect = target.padded(3, (15, 20));
        for case in [
            "underline",
            "alpha",
            "vertical",
            "two backgrounds",
            "gradient",
            "no ink",
            "manual",
        ] {
            let mut src = Vec::new();
            for y in 0..20 {
                for x in 0..15 {
                    let gray = match case {
                        "vertical" if x == 6 => 80,
                        "gradient" => 60 + 8 * x,
                        "two backgrounds" if y >= 17 => 160,
                        _ if case != "no ink" && x == 13 && y == 8 => 25,
                        _ if y == 16 && case != "vertical" => 112,
                        _ => 241,
                    };
                    let alpha = if case == "alpha" && y == 0 && x == 7 {
                        250
                    } else {
                        255
                    };
                    src.extend([gray, gray, gray, alpha]);
                }
            }
            let engine = if case == "manual" {
                InpaintEngine::UiGradient
            } else {
                InpaintEngine::Auto
            };
            let plan = Plan::detect(&src, 15, rect, target, engine);
            assert_eq!(
                matches!(plan.as_ref().map(|p| p.pattern), Some(Pattern::Glyph(_))),
                case == "underline",
                "{case}"
            );
            if case == "underline" || case == "vertical" {
                let patch = plan.unwrap().direct(&|| false).unwrap().unwrap();
                let mut repaired = src.clone();
                composite_patch(&mut repaired, 15, &patch);
                assert!(repaired == src, "{case}");
            }
        }
    }

    #[test]
    fn tight_glyph_does_not_pull_in_neighbors_or_drop_underlines() {
        for (case, width, height, paper, ink, line) in [
            ("date digit", 8, 11, 255, 33, None),
            ("price digit by comma", 9, 15, 240, 23, Some(13)),
            ("name on dark paper", 18, 21, 39, 225, Some(18)),
            ("narrow one", 5, 13, 244, 31, Some(12)),
        ] {
            let target = PixelRect {
                x: 3,
                y: 3,
                width,
                height,
            };
            let (w, h) = (width + 6, height + 6);
            let mut src = Vec::new();
            let mut clean = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let inside = (3..w - 3).contains(&x) && (3..h - 3).contains(&y);
                    let mut tone = paper;
                    if Some(y) == line.map(|k| k + 3) {
                        tone = 133;
                    } else if (4..height).contains(&y) && (x < 3 || x >= w - 3) {
                        tone = if (x + y) % 3 == 0 {
                            ink
                        } else {
                            u8::midpoint(ink, paper)
                        };
                    } else if !inside && y == 2 && x == 4 {
                        tone = u8::midpoint(paper, u8::midpoint(paper, u8::midpoint(paper, ink)));
                    }
                    let p = [tone, tone, tone, 255];
                    clean.extend(p);
                    src.extend(if inside { [ink, ink, ink, 255] } else { p });
                }
            }
            let patch = inpaint_region(
                &Pixels::from(src.clone()),
                (w as u32, h as u32),
                &MaskShape::Rect(target),
                InpaintEngine::Auto,
                || false,
            )
            .unwrap();
            composite_patch(&mut src, w, &patch);
            let wrong = src
                .chunks_exact(4)
                .zip(clean.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(wrong, 0, "{case}");
            assert!(!patch.used_fmm, "{case}");
        }
    }
}
