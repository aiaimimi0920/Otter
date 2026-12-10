//! Presentation-only pixel inspection. All geometry passed here is in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelViewConfig {
    pub crisp_upscale: bool,
    pub show_grid: bool,
}
impl PixelViewConfig {
    pub fn toggle_crisp(&mut self) {
        self.crisp_upscale = !self.crisp_upscale;
        if !self.crisp_upscale {
            self.show_grid = false;
        }
    }
    pub fn toggle_grid(&mut self) {
        self.show_grid = !self.show_grid;
        if self.show_grid {
            self.crisp_upscale = true;
        }
    }
    pub fn use_nearest_neighbor(self, effective_zoom: f32) -> bool {
        self.crisp_upscale && effective_zoom.is_finite() && effective_zoom > 1.005
    }
    pub fn grid_opacity(self, effective_zoom: f32) -> f32 {
        if !self.show_grid || !self.use_nearest_neighbor(effective_zoom) {
            return 0.0;
        }
        ((effective_zoom - 5.5) / 2.5).clamp(0.0, 1.0) * 0.55
    }
}
/// Bounded, allocation-free axis traversal; origin is the full texture's pixel-zero edge.
pub fn visible_grid_lines(
    origin: f32,
    step: f32,
    source_extent: u32,
    clip: (f32, f32),
) -> impl Iterator<Item = f32> {
    let valid = [origin, step, clip.0, clip.1].iter().all(|v| v.is_finite())
        && step > 0.0
        && clip.1 >= clip.0;
    let start = if valid {
        ((clip.0 - origin) / step).ceil().max(0.0) as u32
    } else {
        0
    };
    let end = if valid {
        ((clip.1 - origin) / step)
            .floor()
            .max(0.0)
            .min(source_extent as f32) as u32
    } else {
        0
    };
    let count = if valid && start <= end {
        (end as u64 - start as u64 + 1).min(512) as u32
    } else {
        0
    };
    (0..count)
        .map(move |offset| (origin + (start + offset) as f32 * step).round() + 0.5)
        .filter(move |v| *v >= clip.0 && *v <= clip.1)
}
/// Reject outside points instead of clamping them onto the nearest source pixel.
pub fn source_pixel(
    point: (f32, f32),
    origin: (f32, f32),
    step: (f32, f32),
    size: (u32, u32),
) -> Option<(u32, u32)> {
    if ![point.0, point.1, origin.0, origin.1, step.0, step.1]
        .iter()
        .all(|v| v.is_finite())
        || step.0 <= 0.0
        || step.1 <= 0.0
    {
        return None;
    }
    let x = ((point.0 - origin.0) / step.0).floor();
    let y = ((point.1 - origin.1) / step.1).floor();
    (x >= 0.0 && y >= 0.0 && x < size.0 as f32 && y < size.1 as f32).then_some((x as u32, y as u32))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_pixel_view_sampling_and_linked_toggles() {
        let mut view = PixelViewConfig::default();
        assert!(!view.use_nearest_neighbor(8.0));
        view.toggle_grid();
        assert!(view.crisp_upscale && view.show_grid);
        for zoom in [0.25, 0.5, 1.0, 1.005, f32::NAN, f32::INFINITY] {
            assert!(!view.use_nearest_neighbor(zoom), "{zoom}");
        }
        for zoom in [1.5, 8.0] {
            assert!(view.use_nearest_neighbor(zoom), "{zoom}");
        }
        view.toggle_crisp();
        assert_eq!(view, PixelViewConfig::default());
        view.toggle_crisp();
        view.toggle_grid();
        view.toggle_grid();
        assert!(view.crisp_upscale && !view.show_grid);
    }
    #[test]
    fn pin_pixel_view_grid_threshold_and_cap() {
        let view = PixelViewConfig {
            crisp_upscale: true,
            show_grid: true,
        };
        for zoom in [0.0, 5.49, 5.5] {
            assert_eq!(view.grid_opacity(zoom), 0.0);
        }
        let mut previous = 0.0;
        for tenth in 55..=80 {
            let alpha = view.grid_opacity(tenth as f32 / 10.0);
            assert!(alpha >= previous && alpha <= 0.55);
            previous = alpha;
        }
        assert_eq!(previous, 0.55);
        let lines: Vec<_> = visible_grid_lines(-0.2, 8.0, u32::MAX, (0.0, 100000.0)).collect();
        assert_eq!(lines.len(), 512);
        assert!(lines.iter().all(|v| v.fract() == 0.5));
        for step in [0.0, -1.0, f32::NAN] {
            assert_eq!(visible_grid_lines(0.0, step, 10, (0.0, 100.0)).count(), 0);
        }
    }
    #[test]
    fn pin_pixel_view_hover_uses_half_open_source_bounds() {
        for (point, expected) in [
            ((8.0, 16.0), Some((1, 2))),
            ((-0.1, 0.0), None),
            ((32.0, 0.0), None),
        ] {
            assert_eq!(
                source_pixel(point, (0.0, 0.0), (8.0, 8.0), (4, 4)),
                expected
            );
        }
        assert_eq!(
            source_pixel((0.0, 0.0), (0.0, 0.0), (f32::NAN, 1.0), (4, 4)),
            None
        );
    }
}
