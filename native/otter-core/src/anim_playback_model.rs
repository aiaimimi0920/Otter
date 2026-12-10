//! Window-independent frame addressing, rate and shared HUD geometry.

/// Three minutes at 60 fps, with headroom for encoder delay-split records.
pub const MAX_FRAMES: usize = 12_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    Quarter,
    Half,
    #[default]
    Normal,
    Double,
}

impl Speed {
    pub const ALL: [Self; 4] = [Self::Quarter, Self::Half, Self::Normal, Self::Double];

    pub fn label(self) -> &'static str {
        ["0.25×", "0.5×", "1×", "2×"][self as usize]
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub fn delay(self, ms: u32) -> u32 {
        let ms = if ms <= 10 { 100 } else { ms };
        match self {
            Self::Quarter => ms.saturating_mul(4),
            Self::Half => ms.saturating_mul(2),
            Self::Normal => ms,
            Self::Double => ms.div_ceil(2),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Controller {
    count: usize,
    pub index: usize,
    pub playing: bool,
    pub speed: Speed,
}

impl Controller {
    pub fn new(count: usize) -> Self {
        assert!((2..=MAX_FRAMES).contains(&count));
        Self {
            count,
            index: 0,
            playing: true,
            speed: Speed::Normal,
        }
    }

    pub fn last(self) -> usize {
        self.count - 1
    }

    pub fn step(self, delta: isize) -> usize {
        (self.index as isize + delta).rem_euclid(self.count as isize) as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Toggle,
    Previous,
    Track,
    Next,
    Rate,
    Extract,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn contains(self, [x, y]: [f32; 2]) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn fraction(self, x: f32) -> f32 {
        ((x - self.x - 6.0) / (self.w - 12.0).max(1.0)).clamp(0.0, 1.0)
    }
}

pub struct Layout {
    pub bounds: Rect,
    parts: [Option<(Part, Rect)>; 6],
}

impl Layout {
    pub fn new(width: f32, height: f32) -> Option<Self> {
        if width < 24.0 || height < 24.0 {
            return None;
        }
        let padding = (width / 8.0).min(10.0);
        let h = height.min(52.0) - 2.0 * (height / 8.0).min(10.0);
        let full = width >= 260.0;
        let compact = width < 150.0;
        let w = if compact {
            (width - 2.0 * padding).min(105.0)
        } else {
            (width - 20.0).min(420.0)
        };
        let bounds = Rect {
            x: (width - w) * 0.5,
            y: height - h - (height / 8.0).min(10.0),
            w,
            h,
        };
        let mut parts = [None; 6];
        let mut x = bounds.x;
        let track = w - if full { 170.0 } else { 96.0 };
        let widths = [
            if compact { w } else { 32.0 },
            32.0,
            track,
            32.0,
            42.0,
            32.0,
        ];
        let kinds = [
            Part::Toggle,
            Part::Previous,
            Part::Track,
            Part::Next,
            Part::Rate,
            Part::Extract,
        ];
        for i in 0..if compact {
            1
        } else if full {
            6
        } else {
            4
        } {
            parts[i] = Some((
                kinds[i],
                Rect {
                    x,
                    w: widths[i],
                    ..bounds
                },
            ));
            x += widths[i];
        }
        Some(Self { bounds, parts })
    }

    pub fn parts(&self) -> impl Iterator<Item = (Part, Rect)> + '_ {
        self.parts.iter().flatten().copied()
    }

    pub fn hit(&self, point: [f32; 2]) -> Option<(Part, Rect)> {
        self.parts().find(|(_, rect)| rect.contains(point))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anim_delays_and_steps_wrap_without_changing_the_presented_index() {
        for ms in [0, 5, 10] {
            assert_eq!(Speed::Normal.delay(ms), 100);
            assert_eq!(Speed::Double.delay(ms), 50);
        }
        assert_eq!(Speed::Quarter.delay(16), 64);
        assert_eq!(Speed::Half.delay(5000), 10000);
        assert_eq!(Speed::Double.delay(17), 9);
        let mut player = Controller::new(8);
        assert_eq!((player.step(-1), player.step(-5), player.index), (7, 3, 0));
        player.index = 7;
        assert_eq!((player.step(1), player.step(5)), (0, 4));
    }

    #[test]
    fn anim_hud_has_three_disjoint_layouts() {
        for (width, count) in [(149.0, 1), (150.0, 4), (259.0, 4), (260.0, 6)] {
            let layout = Layout::new(width, 80.0).unwrap();
            let parts: Vec<_> = layout.parts().collect();
            assert_eq!(parts.len(), count);
            for &(part, rect) in &parts {
                assert_eq!(
                    layout.hit([rect.x + rect.w / 2.0, rect.y + 1.0]).unwrap().0,
                    part
                );
            }
            assert!(parts.windows(2).all(|p| p[0].1.x + p[0].1.w <= p[1].1.x));
        }
    }
}
