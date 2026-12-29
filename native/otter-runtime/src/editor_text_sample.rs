//! Match a dominant line of screenshot text without recognizing or retaining its content.
use super::{grid, Color};
use crate::text_annotation::TextFont;

type Histogram = [[usize; 256]; 3];

fn add(hist: &mut Histogram, pixel: &[u8; 4]) {
    for c in 0..3 {
        hist[c][pixel[c] as usize] += 1;
    }
}

fn median(hist: &Histogram, count: usize) -> [u8; 3] {
    std::array::from_fn(|c| {
        let mut n = 0;
        hist[c]
            .iter()
            .position(|v| {
                n += v;
                n > count / 2
            })
            .unwrap() as u8
    })
}

/// Only accept a tightly packed selection, so grid fitting cannot see adjacent text.
pub fn sample_text_style(src: &[u8], width: usize) -> Option<(TextFont, Color)> {
    let (pixels, tail) = src.as_chunks::<4>();
    if !(3..=4096).contains(&width)
        || !tail.is_empty()
        || pixels.len() % width != 0
        || !(6..=1024).contains(&(pixels.len() / width))
        || pixels.len() > 1_048_576
    {
        return None;
    }
    let mut hist = [[0; 256]; 3];
    let mut count = 0;
    for p in pixels.iter().step_by((pixels.len() / 8192).max(1)) {
        if p[3] == 255 {
            add(&mut hist, p);
            count += 1;
        }
    }
    if count < 12 {
        return None;
    }
    let paper = median(&hist, count);
    let delta = |p: &[u8; 4]| {
        if p[3] != 255 {
            return 0;
        }
        p[0].abs_diff(paper[0])
            .max(p[1].abs_diff(paper[1]))
            .max(p[2].abs_diff(paper[2]))
    };
    // Prefer the line with most ink. Bridge isolated empty scanlines within glyphs,
    // but don't fold neighbouring rows or full-width table rules into its height.
    let (mut top, mut bottom, mut mass) = (0, 0, 0);
    let mut best = (0, 0, 0);
    for (y, row) in pixels.chunks_exact(width).enumerate() {
        let n = row.iter().filter(|p| delta(p) >= 32).count();
        if n * 10 >= width * 9 {
            mass = 0;
            continue;
        }
        if n == 0 {
            continue;
        }
        if mass == 0 || y > bottom + 1 {
            top = y;
            mass = 0;
        }
        mass += n;
        bottom = y + 1;
        if (6..=256).contains(&(bottom - top)) && mass > best.0 {
            best = (mass, top, bottom);
        }
    }
    let (mass, top, bottom) = best;
    if mass < 10 {
        return None;
    }
    let line = &pixels[top * width..bottom * width];
    let h = bottom - top;
    let mut contrast = [0usize; 256];
    for p in line {
        contrast[delta(p) as usize] += 1;
    }
    let mut strong = 0;
    let cutoff = (32..256).rev().find(|&i| {
        strong += contrast[i];
        strong >= (mass / 20).max(3)
    })? as u8;
    let mut ink = [[0; 256]; 3];
    let mut columns = vec![false; width];
    let (mut solid, mut transitions) = (0, 0);
    for row in line.chunks_exact(width) {
        let mut prev = false;
        for (x, p) in row.iter().enumerate() {
            let d = delta(p);
            if d >= cutoff {
                add(&mut ink, p);
            }
            let on = d >= (cutoff / 4).max(32);
            columns[x] |= on;
            transitions += usize::from(on && !prev);
            solid += usize::from(u32::from(d) * 100 >= u32::from(cutoff) * 78);
            prev = on;
        }
    }
    let left = columns.iter().position(|&v| v)?;
    let right = columns.iter().rposition(|&v| v)? + 1;
    let area = (right - left) * h;
    if right - left < 3 || mass * 24 < area || mass * 5 > area * 4 || transitions <= h / 2 {
        return None;
    }
    let [b, g, r] = median(&ink, strong);
    let color = Color(r, g, b);
    let grid = grid::fit(
        &src[top * width * 4..bottom * width * 4],
        width,
        left,
        0..h,
        paper,
        color,
    );
    let mut widths: Vec<_> = columns[left..right]
        .split(|v| !v)
        .map(|run| run.len())
        .filter(|&n| n > 0)
        .collect();
    let mid = widths.len() / 2;
    // Repeating narrow digits can also form seams at a multiple of their pitch.
    let typical = *widths.select_nth_unstable(mid).1;
    let grid = grid.filter(|_| widths.len() < 4 || typical * 2 >= h);
    let square = grid.is_some() || typical * 5 >= h * 4;
    let size = grid.as_ref().map_or_else(
        || (h as f32 / if square { 0.94 } else { 0.77 }).round(),
        |g| g.font_size,
    );
    let bold = grid
        .and_then(|g| g.grid_bold)
        .unwrap_or(solid * 10 > area * 3);
    let family = if square {
        "Microsoft YaHei UI"
    } else {
        "Segoe UI"
    };
    Some((TextFont::new(family, size.max(8.), bold)?, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_sample_prefers_dominant_line_and_ignores_padding_rules_and_fringes() {
        for (name, paper, ink) in [
            ("light", 255, [171, 54, 13, 255]),
            ("dark", 24, [230, 241, 255, 255]),
        ] {
            let mut pixels = vec![[paper, paper, paper, 255]; 120 * 60];
            for start in (8..108).step_by(10) {
                for y in 10..26 {
                    for x in 0..7 {
                        if x == 0 || x == 6 || y == 10 || y == 25 {
                            pixels[y * 120 + start + x] = ink;
                        }
                    }
                    pixels[y * 120 + start + 1] = [127, 127, 127, 255];
                }
            }
            pixels[26 * 120..27 * 120].fill([255 - paper, 0, 0, 255]);
            for y in 27..37 {
                pixels[y * 120 + 6..y * 120 + 12].fill([0, 255, 0, 255]);
            }
            let (font, color) = sample_text_style(pixels.as_flattened(), 120).unwrap();
            assert_eq!(color, Color(ink[2], ink[1], ink[0]), "{name}");
            assert_eq!(
                (font.family(), font.font_size(), font.bold()),
                ("Segoe UI", 21., false),
                "{name}"
            );
        }
    }

    #[test]
    fn text_sample_rejects_blank_transparent_malformed_and_solid_rectangles() {
        let mut src = vec![255; 64 * 32 * 4];
        assert!(sample_text_style(&src, 64).is_none());
        for y in 8..24 {
            for x in 8..48 {
                src[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3].fill(0);
            }
        }
        assert!(sample_text_style(&src, 64).is_none());
        assert!(sample_text_style(&src[1..], 64).is_none());
        assert!(sample_text_style(&src, 0).is_none());
        assert!(sample_text_style(&[0; 1024], 16).is_none());
    }
}
