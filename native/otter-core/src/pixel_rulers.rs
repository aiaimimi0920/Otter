//! Bounded ruler geometry in source-image pixels. No input, rendering or sampling.
pub const LIMIT: usize = 128;
pub type Point = [f64; 2];
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Line,
    Angle,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Visibility {
    Always,
    #[default]
    Measuring,
    Export,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: Kind,
    /// Line: start/end; angle: common vertex/first endpoint/second endpoint.
    pub points: [Point; 3],
    pub em: f32,
    /// Source crop at creation; label and hit geometry share these bounds.
    pub bounds: [f64; 4],
}
pub fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
impl Mark {
    pub fn count(&self) -> usize {
        if self.kind == Kind::Line {
            2
        } else {
            3
        }
    }
    pub fn valid(&self) -> bool {
        self.em.is_finite()
            && (1.0..=512.0).contains(&self.em)
            && self
                .points
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
            && self.bounds.iter().all(|v| v.is_finite())
            && self.bounds[2] > 0.
            && self.bounds[3] > 0.
            && distance(self.points[0], self.points[1]) >= 0.5
            && (self.kind == Kind::Line || distance(self.points[0], self.points[2]) >= 0.5)
    }
    pub fn size(&self) -> [u32; 2] {
        std::array::from_fn(|i| (self.points[1][i] - self.points[0][i]).abs().round() as u32)
    }
    pub fn degrees(&self) -> f64 {
        let [v, a, b] = self.points;
        if self.kind == Kind::Line {
            (v[1] - a[1]).atan2(a[0] - v[0]).to_degrees()
        } else {
            let dot = (a[0] - v[0]) * (b[0] - v[0]) + (a[1] - v[1]) * (b[1] - v[1]);
            (dot / (distance(v, a) * distance(v, b)))
                .clamp(-1., 1.)
                .acos()
                .to_degrees()
        }
    }
    pub fn label_origin(&self) -> Point {
        self.label_origin_for(self.label_size())
    }
    pub fn label_origin_for(&self, size: Point) -> Point {
        let p = if self.kind == Kind::Angle {
            self.points[0]
        } else {
            self.points[1]
        };
        let gap = f64::from(self.em) * 0.65;
        std::array::from_fn(|i| {
            let max_origin = (self.bounds[i] + self.bounds[i + 2] - size[i]).max(self.bounds[i]);
            let preferred = p[i] + gap;
            if preferred <= max_origin {
                preferred.max(self.bounds[i])
            } else {
                let flipped = p[i] - gap - size[i];
                if flipped >= self.bounds[i] {
                    flipped.min(max_origin)
                } else {
                    preferred.clamp(self.bounds[i], max_origin)
                }
            }
        })
    }
    pub fn label_size(&self) -> Point {
        [
            (f64::from(self.em) * if self.kind == Kind::Angle { 8.5 } else { 20.0 })
                .min(self.bounds[2]),
            (f64::from(self.em) * if self.kind == Kind::Angle { 3.0 } else { 4.8 })
                .min(self.bounds[3]),
        ]
    }
    pub fn hit(&self, p: Point, tolerance: f64) -> bool {
        let o = self.label_origin();
        let s = self.label_size();
        if (0..2).all(|i| (o[i]..=o[i] + s[i]).contains(&p[i])) {
            return true;
        }
        (1..self.count()).any(|i| segment_distance(p, self.points[0], self.points[i]) <= tolerance)
    }
}
fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length2 = d[0] * d[0] + d[1] * d[1];
    if length2 == 0. {
        return distance(p, a);
    }
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length2).clamp(0., 1.);
    distance(p, [a[0] + t * d[0], a[1] + t * d[1]])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_pixel_metrics_cover_inclination_angles_and_visible_hits() {
        let mut m = Mark {
            kind: Kind::Line,
            points: [[10., 10.], [70., 70.], [10., 70.]],
            em: 12.,
            bounds: [0., 0., 1000., 1000.],
        };
        assert!(m.valid());
        assert_eq!(m.size(), [60, 60]);
        assert!((m.degrees() + 45.).abs() < 1e-10);
        assert!(m.hit([40., 40.], 2.));
        assert!(!m.hit([10., 70.], 2.));
        m.kind = Kind::Angle;
        for (end, expected) in [([70., 70.], 0.), ([70., -50.], 90.), ([-50., -50.], 180.)] {
            m.points[2] = end;
            assert!((m.degrees() - expected).abs() < 1e-5, "{expected}");
        }
        m.points[2] = m.points[0];
        assert!(!m.valid());
        m.points[2] = [f64::NAN, 0.];
        assert!(!m.valid());
    }
}
