//! Explicit export density selection; ordinary export never inherits presentation zoom.
use crate::pin_pixel_view::PixelViewConfig;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportScaleMode {
    #[default]
    Original1x1,
    CurrentPinZoom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinZoomSnapshot {
    pub natural_size: (u32, u32),
    pub display_size: (u32, u32),
    pub pixel_view: PixelViewConfig,
}
impl PinZoomSnapshot {
    pub fn is_scaled(self) -> bool {
        self.natural_size.0.abs_diff(self.display_size.0) > 1
            || self.natural_size.1.abs_diff(self.display_size.1) > 1
    }
    pub fn effective_zoom(self) -> f32 {
        self.display_size.0 as f32 / self.natural_size.0.max(1) as f32
    }
    pub fn can_bake_grid(self, mode: ExportScaleMode) -> bool {
        mode == ExportScaleMode::CurrentPinZoom
            && self.pixel_view.grid_opacity(self.effective_zoom()) > 0.0
    }
    /// Validate final dimensions before allocating any pixel buffers. Original exports
    /// retain their existing budgets; this stricter cap belongs only to scaled output.
    pub fn output(self, mode: ExportScaleMode) -> Option<(u32, u32)> {
        let size = match mode {
            ExportScaleMode::Original1x1 => self.natural_size,
            ExportScaleMode::CurrentPinZoom => self.display_size,
        };
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        if mode == ExportScaleMode::CurrentPinZoom
            && (size.0 > 8192
                || size.1 > 8192
                || u64::from(size.0) * u64::from(size.1) > 32_000_000)
        {
            return None;
        }
        Some(size)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(display_size: (u32, u32)) -> PinZoomSnapshot {
        PinZoomSnapshot {
            natural_size: (32, 32),
            display_size,
            pixel_view: PixelViewConfig {
                crisp_upscale: true,
                show_grid: true,
            },
        }
    }
    #[test]
    fn export_zoom_policy_original_default_and_rounding_tolerance() {
        assert_eq!(ExportScaleMode::default(), ExportScaleMode::Original1x1);
        for size in [(31, 31), (32, 32), (33, 32), (32, 33), (33, 33)] {
            assert!(!snapshot(size).is_scaled(), "{size:?}");
            assert_eq!(
                snapshot(size).output(ExportScaleMode::default()),
                Some((32, 32))
            );
        }
        for size in [(30, 32), (32, 34), (256, 256)] {
            assert!(snapshot(size).is_scaled(), "{size:?}");
        }
    }
    #[test]
    fn export_zoom_policy_rejects_scaled_budget_before_allocation() {
        for (size, permitted) in [
            ((8192, 1), true),
            ((1, 8192), true),
            ((8000, 4000), true),
            ((8000, 4001), false),
            ((8193, 1), false),
            ((1, 8193), false),
            ((0, 2), false),
            ((2, 0), false),
            ((u32::MAX, u32::MAX), false),
        ] {
            assert_eq!(
                snapshot(size)
                    .output(ExportScaleMode::CurrentPinZoom)
                    .is_some(),
                permitted,
                "{size:?}"
            );
        }
        let source = PinZoomSnapshot {
            natural_size: (10000, 100),
            ..snapshot((8000, 80))
        };
        assert_eq!(
            source.output(ExportScaleMode::Original1x1),
            Some((10000, 100))
        );
    }
    #[test]
    fn export_zoom_policy_grid_never_leaks_into_original() {
        let view = snapshot((256, 256));
        assert!(!view.can_bake_grid(ExportScaleMode::Original1x1));
        assert!(view.can_bake_grid(ExportScaleMode::CurrentPinZoom));
        for size in [(16, 16), (32, 32), (176, 176)] {
            assert!(!snapshot(size).can_bake_grid(ExportScaleMode::CurrentPinZoom));
        }
        let disabled = PinZoomSnapshot {
            pixel_view: PixelViewConfig::default(),
            ..view
        };
        assert!(!disabled.can_bake_grid(ExportScaleMode::CurrentPinZoom));
    }
}
