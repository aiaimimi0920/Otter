//! Creation control points for baseline single-segment cubic Beziers; rendering/history retain control points, not sampled polylines.
use crate::viewport::Point;

/// Baseline extension handles sit 28 image pixels beyond endpoints; unavailable at 64 segments.
pub fn extension_handles(points: &[Point]) -> Option<[Point; 2]> {
    if points.len() < 4 || points.len() >= 193 || !(points.len() - 1).is_multiple_of(3) {
        return None;
    }
    Some(std::array::from_fn(|side| {
        let (anchor, tangent) = if side == 0 {
            (points[0], points[1])
        } else {
            (points[points.len() - 1], points[points.len() - 2])
        };
        let length = (anchor.x - tangent.x).hypot(anchor.y - tangent.y);
        let direction = if length > 0.0 {
            Point {
                x: (anchor.x - tangent.x) / length,
                y: (anchor.y - tangent.y) / length,
            }
        } else {
            Point {
                x: if side == 0 { -1.0 } else { 1.0 },
                y: 0.0,
            }
        };
        Point {
            x: anchor.x + direction.x * 28.0,
            y: anchor.y + direction.y * 28.0,
        }
    }))
}

pub fn create(start: Point, end: Point) -> [Point; 4] {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    [
        start,
        Point {
            x: start.x + dx / 3.0 - dy / 4.0,
            y: start.y + dy / 3.0 + dx / 4.0,
        },
        Point {
            x: start.x + dx * 2.0 / 3.0 - dy / 4.0,
            y: start.y + dy * 2.0 / 3.0 + dx / 4.0,
        },
        end,
    ]
}

/// Evaluate the midpoint `B(0.5)` of a single-segment cubic Bezier curve.
pub fn midpoint(points: &[Point]) -> Option<Point> {
    let [p0, p1, p2, p3] = *points else {
        return None;
    };
    Some(Point {
        x: 0.125 * p0.x + 0.375 * p1.x + 0.375 * p2.x + 0.125 * p3.x,
        y: 0.125 * p0.y + 0.375 * p1.y + 0.375 * p2.y + 0.125 * p3.y,
    })
}

/// Shift both interior cubic control points equally so `B(0.5)` passes directly through `target`.
pub fn bow_controls(points: &[Point], target: Point) -> Option<[Point; 2]> {
    let mid = midpoint(points)?;
    let dx = (target.x - mid.x) * (4.0 / 3.0);
    let dy = (target.y - mid.y) * (4.0 / 3.0);
    Some([
        Point {
            x: points[1].x + dx,
            y: points[1].y + dy,
        },
        Point {
            x: points[2].x + dx,
            y: points[2].y + dy,
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn horizontal_curve_matches_baseline_control_offsets() {
        assert_eq!(
            create(Point::default(), Point { x: 60.0, y: 0.0 }),
            [
                Point::default(),
                Point { x: 20.0, y: 15.0 },
                Point { x: 40.0, y: 15.0 },
                Point { x: 60.0, y: 0.0 }
            ]
        );
    }

    #[test]
    fn bow_controls_places_single_segment_midpoint_at_target() {
        let mut curve = create(Point::default(), Point { x: 80.0, y: 0.0 });
        let target = Point { x: 40.0, y: -30.0 };
        let [c1, c2] = bow_controls(&curve, target).unwrap();
        curve[1] = c1;
        curve[2] = c2;
        let mid = midpoint(&curve).unwrap();
        assert!((mid.x - target.x).abs() < 1e-4);
        assert!((mid.y - target.y).abs() < 1e-4);
        assert!(midpoint(&curve[..3]).is_none());
    }
}
