//! Local fallback for links and labels with no usable accessibility rectangle.
//! Inspect the frozen frame, never the page that replaced it after mouse-down.
use super::{focus_control, SopRect};

fn band(hits: &[bool], at: usize, gap: usize) -> Option<(usize, usize)> {
    let seed = (0..hits.len())
        .filter(|&i| hits[i])
        .min_by_key(|&i| i.abs_diff(at))?;
    if seed.abs_diff(at) > gap {
        return None;
    }
    let (mut a, mut b) = (seed, seed);
    for i in (0..seed).rev() {
        if a - i > gap {
            break;
        }
        if hits[i] {
            a = i;
        }
    }
    for (i, &hit) in hits.iter().enumerate().skip(seed + 1) {
        if i - b > gap {
            break;
        }
        if hit {
            b = i;
        }
    }
    Some((a.min(at), b.max(at)))
}

/// A provider may expose only the icon inside a button, or a surrounding toolbar.
/// Refine those two cases only when the frozen pixels support all four sides.
pub fn resolve_control(
    bgra: &[u8],
    size: (u32, u32),
    click: (u32, u32),
    hint: Option<SopRect>,
) -> Option<SopRect> {
    let hint = focus_control(size, click, hint);
    let (w, h) = size;
    if click.0 >= w
        || click.1 >= h
        || (w as usize).checked_mul(h as usize)?.checked_mul(4)? != bgra.len()
    {
        return None;
    }
    if let Some(r) = button(bgra, size, click) {
        if hint.is_none_or(|a| {
            let inside = |p: SopRect, q: SopRect| {
                p.x + 3 >= q.x
                    && p.y + 3 >= q.y
                    && p.right() <= q.right() + 3
                    && p.bottom() <= q.bottom() + 3
            };
            (inside(a, r)
                && r.height <= a.height.saturating_mul(3).max(48)
                && r.width <= a.width.saturating_mul(5).max(144))
                || (inside(r, a) && (a.width > r.width * 2 || a.height > r.height * 2))
        }) {
            return Some(r);
        }
    }
    if hint.is_some_and(|r| r.height <= 96 && r.width <= 360 && r.width <= r.height * 11) {
        return hint;
    }
    label(bgra, size, click).or(hint)
}

pub fn visual_control(bgra: &[u8], size: (u32, u32), click: (u32, u32)) -> Option<SopRect> {
    resolve_control(bgra, size, click, None)
}

// Require aligned horizontal edges and continuous side edges. A single line of
// underlined text, a toolbar separator or a page-wide table rule is not a button.
fn button(buf: &[u8], (w, h): (u32, u32), (x, y): (u32, u32)) -> Option<SopRect> {
    let stride = w as usize * 4;
    let edge = |u: u32, v: u32, step: usize| {
        let pos = v as usize * stride + u as usize * 4;
        (0..3).any(|k| buf[pos + k].abs_diff(buf[pos + k - step]) >= 18)
    };
    let left = x.saturating_sub(400);
    let right = x.saturating_add(401).min(w);
    let mut tops = Vec::new();
    let mut best = None;
    let mut cost = u32::MAX;
    for v in y.saturating_sub(120).max(1)..y.saturating_add(121).min(h) {
        let Some(seed) = (x.saturating_sub(5)..(x + 6).min(w))
            .filter(|&u| edge(u, v, stride))
            .min_by_key(|u| u.abs_diff(x))
        else {
            continue;
        };
        let (mut l, mut r) = (seed, seed + 1);
        while l > left && edge(l - 1, v, stride) {
            l -= 1;
        }
        while r < right && edge(r, v, stride) {
            r += 1;
        }
        if r - l < 12 || r - l > 400 || l == 0 || r == w {
            continue;
        }
        if v <= y {
            tops.push((v, l, r));
            continue;
        }
        for &(t, a, b) in tops.iter().rev() {
            let height = v - t;
            if !(16..=120).contains(&height) || a.abs_diff(l) > 8 || b.abs_diff(r) > 8 {
                continue;
            }
            let side = |start: u32, end: u32| {
                (start.max(1)..=end.min(w - 1)).find(|&u| {
                    (t + 2..v - 2).filter(|&j| edge(u, j, 4)).count() as u32 * 4 >= (height - 4) * 3
                })
            };
            let Some(x0) = side(l.min(a).saturating_sub(9), l.min(a) + 1) else {
                continue;
            };
            let Some(x1) = side(r.max(b) - 1, r.max(b) + 9) else {
                continue;
            };
            let width = x1 - x0;
            if width < 24 || width > height * 11 || width * height >= cost {
                continue;
            }
            let rect = SopRect {
                x: x0,
                y: t,
                width,
                height,
            };
            if focus_control((w, h), (x, y), Some(rect)).is_some() {
                best = Some(rect);
                cost = width * height;
            }
        }
    }
    best
}

fn label(bgra: &[u8], size: (u32, u32), click: (u32, u32)) -> Option<SopRect> {
    let (w, h) = size;
    let (x, y) = click;
    let (left, top) = (x.saturating_sub(220), y.saturating_sub(44));
    let cols = (w.min(x.saturating_add(221)) - left) as usize;
    let rows = (h.min(y.saturating_add(45)) - top) as usize;
    let (cx, cy) = ((x - left) as usize, (y - top) as usize);
    // Vertical strokes give a stable text band even on underlined links. Ignore
    // long vertical separators by excluding edges spanning most of the patch.
    let mut edges = vec![false; rows * cols];
    let mut counts = vec![0; cols];
    for (i, row) in edges.chunks_exact_mut(cols).enumerate() {
        let base = ((top as usize + i) * w as usize + left as usize) * 4;
        for j in 1..cols {
            let p = base + j * 4;
            if (0..3).any(|k| bgra[p + k].abs_diff(bgra[p + k - 4]) >= 35) {
                row[j] = true;
                counts[j] += 1;
            }
        }
    }
    let mut lines = vec![false; rows];
    for (i, row) in edges.chunks_exact_mut(cols).enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v &= counts[j] * 4 < rows * 3;
            lines[i] |= *v && j.abs_diff(cx) <= 26;
        }
    }
    let (a, b) = band(&lines, cy, 4)?;
    if !(4..=58).contains(&(b - a)) {
        return None;
    }
    let mut ink = vec![false; cols];
    for j in 0..cols {
        ink[j] = (a..=b).any(|i| edges[i * cols + j]);
    }
    // A filled glyph contributes only its two edges, up to one em apart.
    let (l, r) = band(&ink, cx, (b - a + 1).clamp(8, 22))?;
    if !(4..=410).contains(&(r - l)) {
        return None;
    }
    let x0 = (left + l as u32).saturating_sub(5);
    let y0 = (top + a as u32).saturating_sub(5);
    focus_control(
        size,
        click,
        Some(SopRect {
            x: x0,
            y: y0,
            width: (left + r as u32).saturating_add(6).min(w) - x0,
            height: (top + b as u32).saturating_add(6).min(h) - y0,
        }),
    )
}

#[test]
fn sop_button_edges_beat_inner_glyph_and_adjacent_toolbar() {
    for (base, fill) in [(255, 210), (18, 46)] {
        let mut pixels = vec![base; 320 * 120 * 4];
        for y in 32..72 {
            for x in (18..128).chain(133..243) {
                let i = (y * 320 + x) * 4;
                pixels[i..i + 3].fill(if (65..80).contains(&x) && (45..58).contains(&y) {
                    0
                } else {
                    fill
                });
            }
        }
        let button = SopRect {
            x: 18,
            y: 32,
            width: 110,
            height: 40,
        };
        let glyph = SopRect {
            x: 65,
            y: 45,
            width: 15,
            height: 13,
        };
        for (pt, hint) in [
            ((20, 38), None),
            ((125, 69), None),
            ((70, 50), Some(glyph)),
            ((72, 48), Some(button)),
        ] {
            assert_eq!(
                resolve_control(&pixels, (320, 120), pt, hint),
                Some(button),
                "{pt:?} {hint:?}"
            );
        }
    }
}

#[test]
fn sop_visual_box_groups_one_link_not_its_neighbors_or_table_lines() {
    let mut img = vec![255; 320 * 100 * 4];
    let hit = |pixels: &[u8]| visual_control(pixels, (320, 100), (105, 46));
    assert_eq!(hit(&img), None);
    for y in 0..100 {
        for x in 0..320 {
            if x == 165
                || y == 65
                || ((37..55).contains(&y)
                    && ((75..143).contains(&x) || (190..254).contains(&x))
                    && x % 17 < 13)
            {
                img[(y * 320 + x) * 4 + 1..(y * 320 + x) * 4 + 3].fill(0);
            }
        }
    }
    let r = hit(&img).unwrap();
    assert!(
        r.x < 75
            && r.right() >= 143
            && r.right() < 165
            && r.y < 37
            && (55..65).contains(&r.bottom()),
        "{r:?}"
    );
    assert!(hit(&img[..32]).is_none());
}
