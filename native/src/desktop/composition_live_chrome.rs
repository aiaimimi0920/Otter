//! Live chrome never enters the image beyond the original perimeter and L arms.
//! The owned external halo shares the same phase and palette.
use super::*;
const PERIMETER_LINE: f32 = 1.5;
const CORNER_CASING: f32 = 6.5;
const CORNER_THICK: f32 = 4.5;
const CORNER_THICK_HOT: f32 = 5.5;
const SMALL_ARM: f32 = 16.0;
const HIT: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum WatchRule {
    Change,
    Red,
    Green,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) enum WatchFeed {
    #[default]
    Active,
    Held,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct ChromeFlags {
    pub alert: Option<(WatchRule, u16)>,
    pub armed: Option<(Option<WatchRule>, WatchFeed, bool)>,
    pub dpi: u32,
    pub selected: bool,
    pub corner_hovered: bool,
    pub unpinned_topmost: bool,
}

impl WatchRule {
    pub(super) fn rgb(self) -> [u8; 3] {
        match self {
            Self::Change => [0xf5, 0x9e, 0x0b],
            Self::Red => [0xf4, 0x3f, 0x5e],
            Self::Green => [0x10, 0xb9, 0x81],
        }
    }
}

pub(super) struct BreathingMetrics {
    pub pad_px: usize,
    pub spread_px: f32,
    pub rim_px: f32,
    pub strength: f32,
}

pub(super) fn breathing_metrics(permille: u16, dpi: u32) -> BreathingMetrics {
    let scale = dpi.clamp(96, 768) as f32 / 96.;
    let left = f32::from(permille.min(1000)) / 1000.;
    let wave = 0.5 - 0.5 * ((1. - left) * 3.5 * std::f32::consts::TAU).cos();
    // Smoothly return to the original frame in the final second.
    let x = (left * 4.).min(1.);
    let fade = x * x * (3. - 2. * x);
    BreathingMetrics {
        pad_px: (18. * scale).round() as usize,
        spread_px: (4. + 11. * wave) * scale * fade,
        rim_px: (2. + 1.5 * wave) * scale * fade,
        strength: (0.62 + 0.38 * wave) * fade,
    }
}

pub(super) struct Chrome {
    green: ID2D1SolidColorBrush,
    yellow: ID2D1SolidColorBrush,
    scratch: ID2D1SolidColorBrush,
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn arm_length(size: D2D_SIZE_U) -> (f32, f32) {
    let (w, h) = (size.width as f32, size.height as f32);
    let base = if size.width <= 96 || size.height <= 96 {
        SMALL_ARM
    } else {
        (w.min(h) * 0.11).clamp(20.0, 30.0)
    };
    (base.min(w / 2.0), base.min(h / 2.0))
}

fn arms_with(size: D2D_SIZE_U, arm_extra: f32, thickness: f32) -> [D2D_RECT_F; 8] {
    let (w, h) = (size.width as f32, size.height as f32);
    let (ax, ay) = arm_length(size);
    let (x, y) = ((ax + arm_extra).min(w / 2.0), (ay + arm_extra).min(h / 2.0));
    let t = thickness.min(w / 2.0).min(h / 2.0);
    [
        rect(0.0, 0.0, x, t),
        rect(0.0, 0.0, t, y),
        rect(w - x, 0.0, w, t),
        rect(w - t, 0.0, w, y),
        rect(0.0, h - t, x, h),
        rect(0.0, h - y, t, h),
        rect(w - x, h - t, w, h),
        rect(w - t, h - y, w, h),
    ]
}

fn arms(size: D2D_SIZE_U, thickness: f32) -> [D2D_RECT_F; 8] {
    arms_with(size, 0.0, thickness)
}

pub(super) fn hit(size: D2D_SIZE_U, point: (f32, f32)) -> bool {
    size.width != 0
        && size.height != 0
        && arms(size, HIT).iter().any(|r| {
            point.0 >= r.left && point.0 < r.right && point.1 >= r.top && point.1 < r.bottom
        })
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a,
    }
}

fn blend(base: D2D1_COLOR_F, rgb: [u8; 3], k: f32) -> D2D1_COLOR_F {
    let [r, g, b] = rgb.map(|v| f32::from(v) / 255.);
    D2D1_COLOR_F {
        r: base.r + (r - base.r) * k,
        g: base.g + (g - base.g) * k,
        b: base.b + (b - base.b) * k,
        a: base.a + (1. - base.a) * k,
    }
}

/// A pre-frame visual is never a captured frame or an input target.
pub(super) fn draw_waiting(target: &ID2D1RenderTarget, size: D2D_SIZE_U) -> Result<()> {
    let (w, h) = (size.width as f32, size.height as f32);
    let t = 1.5f32.min(w).min(h);
    unsafe {
        target.Clear(Some(&rgba(17, 20, 24, 0.10)));
        let edge = target.CreateSolidColorBrush(&rgba(217, 255, 56, 1.0), None)?;
        for line in [
            rect(0., 0., w, t),
            rect(0., h - t, w, h),
            rect(0., 0., t, h),
            rect(w - t, 0., w, h),
        ] {
            target.FillRectangle(&line, &edge);
        }
    }
    Ok(())
}

impl Chrome {
    pub(super) fn new(target: &ID2D1RenderTarget) -> Result<Self> {
        unsafe {
            Ok(Self {
                green: target.CreateSolidColorBrush(&rgba(34, 197, 94, 0.92), None)?,
                yellow: target.CreateSolidColorBrush(&rgba(217, 255, 56, 1.0), None)?,
                scratch: target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
            })
        }
    }

    pub(super) unsafe fn draw(
        &self,
        target: &ID2D1RenderTarget,
        size: D2D_SIZE_U,
        flags: ChromeFlags,
    ) {
        let (w, h) = (size.width as f32, size.height as f32);
        let hot = flags.selected || flags.corner_hovered;
        let t = PERIMETER_LINE.min(w / 2.0).min(h / 2.0);
        let alert = flags
            .alert
            .map(|(rule, rem)| (rule.rgb(), breathing_metrics(rem, flags.dpi).strength));
        let unpinned_edge = rgba(100, 138, 124, 0.62);
        let edge = if let Some((rgb, k)) = alert {
            let base = if hot {
                self.yellow.GetColor()
            } else if flags.unpinned_topmost {
                unpinned_edge
            } else {
                self.green.GetColor()
            };
            self.scratch.SetColor(&blend(base, rgb, k));
            &self.scratch
        } else if hot {
            &self.yellow
        } else if flags.unpinned_topmost {
            self.scratch.SetColor(&unpinned_edge);
            &self.scratch
        } else {
            &self.green
        };
        for r in [
            rect(0.0, 0.0, w, t),
            rect(0.0, h - t, w, h),
            rect(0.0, 0.0, t, h),
            rect(w - t, 0.0, w, h),
        ] {
            target.FillRectangle(&r, edge);
        }

        // High-contrast dark obsidian outer casing around the 4 L-brackets so they pop on white/light apps too.
        self.scratch.SetColor(&rgba(11, 14, 20, 0.92));
        for r in arms_with(size, 2.0, CORNER_CASING) {
            target.FillRectangle(&r, &self.scratch);
        }

        // Bold `#D9FF38` corner brackets harmonized during alerts and softened when unpinned from topmost.
        let corner_w = if hot { CORNER_THICK_HOT } else { CORNER_THICK };
        let corner = if let Some((rgb, k)) = alert {
            self.scratch
                .SetColor(&blend(self.yellow.GetColor(), rgb, 0.68 * k));
            &self.scratch
        } else if !hot && flags.unpinned_topmost {
            self.scratch.SetColor(&rgba(186, 218, 78, 0.80));
            &self.scratch
        } else {
            &self.yellow
        };
        for r in arms(size, corner_w) {
            target.FillRectangle(&r, corner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_chrome_hit_is_only_clipped_l_arms_and_all_rectangles_stay_inside() {
        let size = D2D_SIZE_U {
            width: 64,
            height: 48,
        };
        for p in [(0.0, 0.0), (15.0, 4.0), (4.0, 15.0), (63.0, 47.0)] {
            assert!(hit(size, p));
        }
        for p in [
            (8.0, 8.0),
            (16.0, 0.0),
            (32.0, 1.0),
            (64.0, 47.0),
            (-1.0, 0.0),
        ] {
            assert!(!hit(size, p));
        }
        // Larger real-world Live Pin windows get expanded 20..30px bold L-arms while keeping `(8, 8)` interior free.
        let large = D2D_SIZE_U {
            width: 480,
            height: 320,
        };
        assert!(hit(large, (24.0, 3.0)));
        for (x, y) in [(0., 0.), (479., 0.), (0., 319.), (479., 319.)] {
            let point = |dx: f32, dy: f32| ((x - dx).abs(), (y - dy).abs());
            assert!(hit(large, point(5., 8.)));
            assert!(hit(large, point(8., 5.)));
            assert!(!hit(large, point(6., 6.)));
            assert!(!hit(large, point(8., 8.)));
        }
        for (width, height) in [(0, 0), (1, 1), (1, 256), (256, 1), (32, 32), (8192, 1)] {
            for r in arms(D2D_SIZE_U { width, height }, HIT) {
                assert!(
                    r.left >= 0.0
                        && r.top >= 0.0
                        && r.right <= width as f32
                        && r.bottom <= height as f32
                );
                assert!(r.left <= r.right && r.top <= r.bottom);
            }
        }
        assert!(!hit(D2D_SIZE_U::default(), (0.0, 0.0)));
    }
}
