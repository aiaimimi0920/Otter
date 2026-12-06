//! Watermark placement in final output pixels. No image, clock, account or
//! window metadata is accessible to this geometry layer.
pub const MAX_INSTANCES: usize = 2048;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    BottomCenter,
}
#[derive(Debug, Clone, Copy)]
pub enum Layout {
    Badge(Anchor),
    Tile { angle: i16, step: [u32; 2] },
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub center: [f64; 2],
    pub angle: i16,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Dimensions,
    Angle,
    Step,
}

/// Centers are relative to the output; the painter clips rotated glyphs at
/// the output rectangle. For enormous outputs coarsen the entire lattice
/// instead of stopping after the first rows and leaving an unmarked corner.
pub fn visit(
    output: [u32; 2],
    glyph: [f64; 2],
    layout: Layout,
    mut emit: impl FnMut(Placement),
) -> Result<usize, Error> {
    if output.iter().any(|n| !(1..=1_000_000).contains(n))
        || glyph
            .iter()
            .any(|n| !n.is_finite() || *n <= 0. || *n > 1_000_000.)
    {
        return Err(Error::Dimensions);
    }
    let [w, h] = output.map(f64::from);
    let [gw, gh] = glyph;
    let Layout::Tile { angle, step } = layout else {
        let Layout::Badge(anchor) = layout else {
            unreachable!()
        };
        let px = (gw / 2. + 8.).min(w / 2.);
        let py = (gh / 2. + 8.).min(h / 2.);
        let center = match anchor {
            Anchor::TopLeft => [px, py],
            Anchor::TopRight => [w - px, py],
            Anchor::BottomLeft => [px, h - py],
            Anchor::BottomRight => [w - px, h - py],
            Anchor::BottomCenter => [w / 2., h - py],
        };
        emit(Placement { center, angle: 0 });
        return Ok(1);
    };
    if !(-45..=45).contains(&angle) {
        return Err(Error::Angle);
    }
    if step.iter().any(|v| !(48..=1_000_000).contains(v)) {
        return Err(Error::Step);
    }
    let (sin, cos) = f64::from(angle).to_radians().sin_cos();
    // Rotate the four output corners back to lattice space. Expand by
    // half the glyph size so offscreen centers with visible ink are visited.
    let rx = (w * cos.abs() + h * sin.abs() + gw) / 2.;
    let ry = (h * cos.abs() + w * sin.abs() + gh) / 2.;
    let [mut sx, mut sy] = step.map(f64::from);
    let (nx, ny) = loop {
        let nx = (rx / sx + 0.5).ceil() as i64;
        let ny = (ry / sy).ceil() as i64;
        let total = (2 * nx + 1) * (2 * ny + 1);
        if total <= MAX_INSTANCES as i64 {
            break (nx, ny);
        }
        let scale = (total as f64 / MAX_INSTANCES as f64).sqrt().max(1.1);
        sx *= scale;
        sy *= scale;
    };
    let mut n = 0;
    for row in -ny..=ny {
        let v = row as f64 * sy;
        if v.abs() > ry {
            continue;
        }
        for col in -nx..=nx {
            let u = (col as f64 + 0.5 * (row.rem_euclid(2) as f64)) * sx;
            if u.abs() > rx {
                continue;
            }
            let x = w / 2. + u * cos - v * sin;
            let y = h / 2. + u * sin + v * cos;
            let ex = (gw * cos.abs() + gh * sin.abs()) / 2.;
            let ey = (gw * sin.abs() + gh * cos.abs()) / 2.;
            if x + ex <= 0. || x - ex >= w || y + ey <= 0. || y - ey >= h {
                continue;
            }
            emit(Placement {
                center: [x, y],
                angle,
            });
            n += 1;
        }
    }
    Ok(n)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_staggered_tiles_cover_all_quadrants_with_a_hard_bound() {
        for angle in [-45, 0, 31, 45] {
            for size in [[512, 768], [65_000, 85_000], [1_000_000, 1_000_000]] {
                let mut quadrants = [false; 4];
                let mut count = 0;
                let n = visit(
                    size,
                    [96., 32.],
                    Layout::Tile {
                        angle,
                        step: [48, 64],
                    },
                    |p| {
                        assert_eq!(p.angle, angle);
                        let [x, y] = p.center;
                        quadrants[usize::from(x > size[0] as f64 / 2.)
                            + 2 * usize::from(y > size[1] as f64 / 2.)] = true;
                        count += 1;
                    },
                )
                .unwrap();
                assert_eq!(n, count);
                assert!(n <= MAX_INSTANCES && quadrants.iter().all(|v| *v));
            }
        }
    }
    #[test]
    fn badge_centers_and_invalid_layouts_do_not_depend_on_user_metadata() {
        for (a, p) in [
            (Anchor::TopLeft, [28., 18.]),
            (Anchor::TopRight, [72., 18.]),
            (Anchor::BottomLeft, [28., 62.]),
            (Anchor::BottomRight, [72., 62.]),
            (Anchor::BottomCenter, [50., 62.]),
        ] {
            let mut drawn = Vec::new();
            assert_eq!(
                visit([100, 80], [40., 20.], Layout::Badge(a), |v| drawn.push(v)),
                Ok(1),
                "{a:?}"
            );
            assert_eq!(
                drawn,
                [Placement {
                    center: p,
                    angle: 0
                }],
                "{a:?}"
            );
        }
        for (size, glyph, angle, step, error) in [
            ([0, 64], [42., 12.], 0, [48, 48], Error::Dimensions),
            ([64, 64], [f64::NAN, 12.], 0, [48, 48], Error::Dimensions),
            ([64, 64], [42., 12.], 46, [48, 48], Error::Angle),
            ([64, 64], [42., 12.], 0, [47, 48], Error::Step),
        ] {
            assert_eq!(
                visit(size, glyph, Layout::Tile { angle, step }, |_| panic!(
                    "invalid layout emitted ink"
                )),
                Err(error)
            );
        }
    }
}
