//! Geometry in document units. Fill, opacity and corner radius have one owner:
//! the existing stroke style. Legacy text retains its fixed four-unit inset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    width: f32,
    padding: f32,
    min_height: f32,
}
impl TextBox {
    pub fn new(width: f32, padding: f32) -> Option<Self> {
        (width.is_finite()
            && padding.is_finite()
            && (1.0..=1_000_000.0).contains(&width)
            && (0.0..=100_000.0).contains(&padding)
            && width - 2.0 * padding >= 1.0)
            .then_some(Self {
                width,
                padding,
                min_height: 0.0,
            })
    }
    pub fn with_min_height(mut self, min_height: f32) -> Option<Self> {
        if !min_height.is_finite() || !(0.0..=1_000_000.0).contains(&min_height) {
            return None;
        }
        self.min_height = if min_height <= 2.0 * self.padding + 1.0 {
            0.0
        } else {
            min_height
        };
        Some(self)
    }
    pub fn width(self) -> f32 {
        self.width
    }
    pub fn padding(self) -> f32 {
        self.padding
    }
    pub fn min_height(self) -> f32 {
        self.min_height
    }
    pub fn scaled(self, scale: f32) -> Option<Self> {
        let mut next = Self::new(self.width * scale, self.padding * scale)?;
        if self.min_height > 0.0 {
            next = next.with_min_height(self.min_height * scale)?;
        }
        Some(next)
    }
}
