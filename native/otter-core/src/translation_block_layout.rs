//! Shared source-pixel hit geometry and bounded font fitting; the host measures real glyphs.

pub const MAX_BLOCKS: usize = 128;
pub const MAX_TEXT_CHARS: usize = 2048;
pub const MIN_POINT_SIZE: f32 = 9.;
pub const MAX_POINT_SIZE: f32 = 48.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl PixelRect {
    pub fn clipped(box_xywh: [f64; 4], size: (u32, u32)) -> Option<Self> {
        let [left, top, width, height] = box_xywh;
        let right = left + width;
        let bottom = top + height;
        if ![left, top, right, bottom].iter().all(|v| v.is_finite())
            || right <= left
            || bottom <= top
        {
            return None;
        }
        let limit = |value: f64, bound: u32| value.clamp(0., f64::from(bound)) as usize;
        let (x, y) = (limit(left.floor(), size.0), limit(top.floor(), size.1));
        let (right, bottom) = (limit(right.ceil(), size.0), limit(bottom.ceil(), size.1));
        (x < right && y < bottom).then(|| Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }

    pub fn right(self) -> usize {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> usize {
        self.y.saturating_add(self.height)
    }

    pub fn padded(self, amount: usize, size: (usize, usize)) -> Self {
        let x = self.x.saturating_sub(amount);
        let y = self.y.saturating_sub(amount);
        Self {
            x,
            y,
            width: self
                .right()
                .saturating_add(amount)
                .min(size.0)
                .saturating_sub(x),
            height: self
                .bottom()
                .saturating_add(amount)
                .min(size.1)
                .saturating_sub(y),
        }
    }

    pub fn contains(self, [x, y]: [f32; 2]) -> bool {
        x >= self.x as f32
            && x < self.right() as f32
            && y >= self.y as f32
            && y < self.bottom() as f32
    }

    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Center,
    Paragraph,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    pub lines: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub em: f32,
    pub alignment: Alignment,
    /// False means the renderer must clip or trim at the prescribed minimum.
    pub fully_visible: bool,
}

/// Measure at a fixed width in 96-DPI document units; use the same measure for display and export.
pub fn fit(rect: PixelRect, source_lines: usize, measure: impl Fn(f32, f32) -> Metrics) -> Fit {
    let [width, height] = text_extent(rect);
    let min = MIN_POINT_SIZE * (96. / 72.);
    let max = (MAX_POINT_SIZE * (96. / 72.)).min(height.max(min));
    let fits = |m: Metrics| m.width <= width && m.height <= height;
    let first = measure(min, width);
    let (mut em, mut metrics) = (min, first);
    if fits(first) {
        let upper = measure(max, width);
        if fits(upper) {
            (em, metrics) = (max, upper);
        } else {
            let mut hi = max;
            for _ in 0..9 {
                let mid = (em + hi) * 0.5;
                let candidate = measure(mid, width);
                if fits(candidate) {
                    (em, metrics) = (mid, candidate);
                } else {
                    hi = mid;
                }
            }
        }
    }
    let alignment = if source_lines == 1
        && metrics.lines == 1
        && rect.width <= rect.height.saturating_mul(12)
    {
        Alignment::Center
    } else {
        Alignment::Paragraph
    };
    Fit {
        em,
        alignment,
        fully_visible: fits(metrics),
    }
}

pub fn text_extent(rect: PixelRect) -> [f32; 2] {
    [
        rect.width.saturating_sub(2).max(1) as f32,
        rect.height.saturating_sub(2).max(1) as f32,
    ]
}
