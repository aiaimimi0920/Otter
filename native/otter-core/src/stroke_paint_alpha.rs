//! Independent stroke/fill alpha; annotation groups still own overall opacity without folding it into either color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintAlpha {
    stroke: f32,
    fill: f32,
}
impl Default for PaintAlpha {
    fn default() -> Self {
        Self {
            stroke: 1.0,
            fill: 1.0,
        }
    }
}
impl PaintAlpha {
    pub fn new(stroke: f32, fill: f32) -> Option<Self> {
        [stroke, fill]
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            .then_some(Self { stroke, fill })
    }
    pub fn stroke(self) -> f32 {
        self.stroke
    }
    pub fn fill(self) -> f32 {
        self.fill
    }
    pub(super) fn opaque_stroke(&mut self) {
        self.stroke = 1.0;
    }
    pub(super) fn opaque_fill(&mut self) {
        self.fill = 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_alpha_is_finite_bounded_and_defaults_to_legacy_opaque() {
        let default = PaintAlpha::default();
        assert_eq!((default.stroke(), default.fill()), (1.0, 1.0));
        for invalid in [-1.0, 1.01, f32::INFINITY, f32::NAN] {
            assert!(PaintAlpha::new(invalid, 0.5).is_none());
            assert!(PaintAlpha::new(0.5, invalid).is_none());
        }
        for (stroke, fill) in [(0.0, 0.25), (0.5, 1.0)] {
            let alpha = PaintAlpha::new(stroke, fill).unwrap();
            assert_eq!((alpha.stroke(), alpha.fill()), (stroke, fill));
        }
    }
}
