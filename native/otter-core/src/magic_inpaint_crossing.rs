//! Find a wide dark band between bright faces before similar backgrounds
//! on the other axis can win a whole-profile comparison.
use super::{PixelRect, Projection, MAX_SIDE, R};

struct Band {
    start: i32,
    end: i32,
    contrast: i32,
    shade: i32,
}

// The texture gate guarantees a three-pixel halo including the corners.
// Average a 6x3 window along that halo, never through the erased pixels.
fn band(data: &[u8], origin: usize, len: usize, along: usize, outward: isize) -> Option<Band> {
    const WINDOW: usize = 6;
    let origin = origin - along * R;
    let len = len + 2 * R;
    let mut sums = [0i32; MAX_SIDE + 2 * R + 1];
    for k in 0..len {
        let mut sum = sums[k];
        for j in 0..R {
            let i = (origin + k * along)
                .checked_add_signed(outward * j as isize)
                .expect("known halo");
            sum += i32::from(data[i]) + i32::from(data[i + 1]) + i32::from(data[i + 2]);
        }
        sums[k + 1] = sum;
    }
    let mean = |i: usize| (sums[i + WINDOW] - sums[i]) / (WINDOW * R * 3) as i32;
    // Require two independent bright shoulders. A single step is not a band.
    let (shade, mid) = (WINDOW..=len - 2 * WINDOW).map(|i| (mean(i), i)).min()?;
    let before = (0..=mid - WINDOW).map(mean).max()?;
    let after = (mid + WINDOW..=len - WINDOW).map(mean).max()?;
    let contrast = before.min(after) - shade;
    if contrast < 64 {
        return None;
    }
    let threshold = shade + contrast / 2;
    let start = (0..mid).rev().find(|&i| mean(i) > threshold)?;
    let end = (mid..=len - WINDOW).find(|&i| mean(i) > threshold)?;
    if end - start < 20 || (end - start) * 4 > len * 3 {
        return None;
    }
    Some(Band {
        start: start as i32,
        end: end as i32,
        contrast,
        shade,
    })
}

pub(super) fn detect(out: &[u8], rect: PixelRect, target: PixelRect) -> Option<(Projection, i32)> {
    let pitch = rect.width * 4;
    let base = (target.y - rect.y) * pitch + (target.x - rect.x) * 4;
    let pair = |span: usize, len: usize, across: usize, along: usize| {
        let a = band(out, base - across, len, along, -(across as isize))?;
        let b = band(out, base + span * across, len, along, across as isize)?;
        let first = b.start - a.start;
        let last = b.end - a.end;
        // Keep the override conservative: average coverage >= 1/4, consistent
        // width, darkness and slope, and at least one strong contrast anchor.
        if (a.end - a.start + b.end - b.start) * 2 < len as i32
            || (first - last).abs() > 28
            || (a.shade - b.shade).abs() > 64
            || first.abs().max(last.abs()) > span as i32 / 2
            || a.contrast.max(b.contrast) < 120
            || a.contrast + b.contrast < 200
        {
            return None;
        }
        Some((first + last) / 2)
    };
    match (
        pair(target.width, target.height, 4, pitch),
        pair(target.height, target.width, pitch, 4),
    ) {
        (Some(d), None) => Some((Projection::Horizontal, d)),
        (None, Some(d)) => Some((Projection::Vertical, d)),
        _ => None, // Crossings on both axes are ambiguous.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_unique_exterior_pair_can_override_the_profile_fit() {
        let target = PixelRect {
            x: 10,
            y: 16,
            width: 128,
            height: 80,
        };
        let rect = target.padded(R, (150, 100));
        for case in [
            "pair",
            "one side",
            "both axes",
            "narrow",
            "low contrast",
            "step",
        ] {
            let mut data = vec![230; rect.width * rect.height * 4];
            for y in 0..rect.height {
                for x in 0..rect.width {
                    let far = x >= rect.width - R;
                    let start = if far { 25 } else { 18 };
                    let width = match case {
                        "narrow" => 12,
                        "step" => 80,
                        _ => 32,
                    };
                    let side = (x < R || (far && case != "one side"))
                        && (start..start + width).contains(&y);
                    let other = case == "both axes"
                        && (45..95).contains(&x)
                        && (y < R || y >= rect.height - R);
                    if side || other {
                        let i = (y * rect.width + x) * 4;
                        data[i..i + 3].fill(if case == "low contrast" { 150 } else { 40 });
                    }
                }
            }
            for fill in [0, 255] {
                for y in R..rect.height - R {
                    let i = (y * rect.width + R) * 4;
                    data[i..i + target.width * 4].fill(fill);
                }
                let result = detect(&data, rect, target);
                if case == "pair" {
                    assert!(matches!(result, Some((Projection::Horizontal, 7))));
                } else {
                    assert!(result.is_none(), "{case}");
                }
            }
        }
    }
}
