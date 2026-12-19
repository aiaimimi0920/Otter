//! Completed blur-image snapshots; annotation/undo/export share pixels without whole-image copies.
use crate::{pixels::Pixels, viewport::checked_image_bytes};
#[derive(Clone, Debug)]
pub struct BlurImage {
    width: u32,
    height: u32,
    pixels: Pixels,
    strength: f32,
    frame: crate::crop_geometry::Rect,
    effect_clip: Option<crate::crop_geometry::Rect>,
    effect_mask_scale: (f32, f32),
}

impl BlurImage {
    pub fn prepare_spotlight(
        source: &Pixels,
        size: (u32, u32),
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, crate::blur::BlurError> {
        Self::prepare_spotlight_ref(source, size, strength, projection, &cancelled)
    }

    pub fn prepare_spotlight_atomic(
        source: &Pixels,
        size: (u32, u32),
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, crate::blur::BlurError> {
        let (sx, sy) = projection
            .and_then(|p| p.density_for(size))
            .unwrap_or((1., 1.));
        let pixels = crate::blur::scaled::spotlight_scaled_atomic(
            source,
            size,
            strength,
            (sx as f32, sy as f32),
            cancel,
        )?;
        let area = crate::blur::Region {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        Self::from_working_raster(size, area, pixels, strength, projection)
            .ok_or(crate::blur::BlurError::InvalidInput)
    }

    pub fn prepare_spotlight_ref<F: Fn() -> bool>(
        source: &Pixels,
        size: (u32, u32),
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
        cancelled: &F,
    ) -> Result<Self, crate::blur::BlurError> {
        let (sx, sy) = projection
            .and_then(|p| p.density_for(size))
            .unwrap_or((1., 1.));
        let pixels = crate::blur::scaled::spotlight_scaled_ref(
            source,
            size,
            strength,
            (sx as f32, sy as f32),
            cancelled,
        )?;
        let area = crate::blur::Region {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        Self::from_working_raster(size, area, pixels, strength, projection)
            .ok_or(crate::blur::BlurError::InvalidInput)
    }

    pub fn prepare(
        source: &Pixels,
        size: (u32, u32),
        area: crate::blur::Region,
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, crate::blur::BlurError> {
        Self::prepare_ref(source, size, area, strength, projection, &cancelled)
    }

    pub fn prepare_atomic(
        source: &Pixels,
        size: (u32, u32),
        area: crate::blur::Region,
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, crate::blur::BlurError> {
        use crate::blur::{self, BlurError};
        let density = projection.and_then(|p| p.density_for(size).map(|scale| (p.target, scale)));
        let pixels = if let Some((_, (x, y))) = density {
            blur::scaled::region_scaled_atomic(
                source,
                size,
                area,
                strength,
                (x as f32, y as f32),
                cancel,
            )?
        } else {
            blur::region_precise_atomic(source, size, area, strength, cancel)?
        };
        Self::from_working_raster(size, area, pixels, strength, projection)
            .ok_or(BlurError::InvalidInput)
    }

    pub fn prepare_ref<F: Fn() -> bool>(
        source: &Pixels,
        size: (u32, u32),
        area: crate::blur::Region,
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
        cancelled: &F,
    ) -> Result<Self, crate::blur::BlurError> {
        use crate::blur::{self, BlurError};
        let density = projection.and_then(|p| p.density_for(size).map(|scale| (p.target, scale)));
        let pixels = if let Some((_, (x, y))) = density {
            blur::scaled::region_scaled_ref(
                source,
                size,
                area,
                strength,
                (x as f32, y as f32),
                cancelled,
            )?
        } else {
            blur::region_precise_ref(source, size, area, strength, cancelled)?
        };
        Self::from_working_raster(size, area, pixels, strength, projection)
            .ok_or(BlurError::InvalidInput)
    }

    pub fn from_working_raster(
        size: (u32, u32),
        area: crate::blur::Region,
        pixels: Pixels,
        strength: f32,
        projection: Option<crate::image_projection::Projection>,
    ) -> Option<Self> {
        let image = Self::with_strength(area.width, area.height, pixels, strength)?;
        if let Some((x, y)) = projection.and_then(|p| p.density_for(size)) {
            image.with_frame(crate::crop_geometry::Rect {
                x: f64::from(area.x) / x,
                y: f64::from(area.y) / y,
                width: f64::from(area.width) / x,
                height: f64::from(area.height) / y,
            })
        } else {
            Some(image)
        }
    }

    pub fn new(width: u32, height: u32, pixels: Pixels, sigma: u8) -> Option<Self> {
        Self::with_strength(width, height, pixels, sigma as f32)
    }
    pub fn with_strength(width: u32, height: u32, pixels: Pixels, strength: f32) -> Option<Self> {
        (checked_image_bytes(width, height) == Some(pixels.len())
            && strength.is_finite()
            && (1.0..=64.0).contains(&strength))
        .then_some(Self {
            width,
            height,
            pixels,
            strength,
            effect_clip: None,
            effect_mask_scale: (1.0, 1.0),
            frame: crate::crop_geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: width as f64,
                height: height as f64,
            },
        })
    }
    pub fn sigma(&self) -> u8 {
        self.strength.round() as u8
    }
    /// Transformations/recomputation must use unrounded intensity; sigma serves only existing integer controls.
    pub fn strength(&self) -> f32 {
        self.strength
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn pixels(&self) -> &Pixels {
        &self.pixels
    }
    /// Change only logical texture-sampling boxes while sharing pixels; export density must not change annotation geometry.
    pub fn with_frame(mut self, frame: crate::crop_geometry::Rect) -> Option<Self> {
        if ![frame.x, frame.y, frame.width, frame.height]
            .iter()
            .all(|v| v.is_finite())
            || frame.x.abs() > 1_000_000.0
            || frame.y.abs() > 1_000_000.0
            || frame.width <= 0.0
            || frame.height <= 0.0
            || frame.width > 1_000_000.0
            || frame.height > 1_000_000.0
            || (frame.width / self.width as f64) as f32 <= 0.0
            || (frame.height / self.height as f64) as f32 <= 0.0
        {
            return None;
        }
        self.frame = frame;
        Some(self)
    }
    pub fn frame(&self) -> crate::crop_geometry::Rect {
        self.frame
    }
    /// Local export textures: frame bounds the whole effect; clip bounds sampled color only, not white coverage.
    pub fn with_effect_clip(mut self, clip: crate::crop_geometry::Rect) -> Option<Self> {
        if ![clip.x, clip.y, clip.width, clip.height]
            .iter()
            .all(|v| v.is_finite())
            || clip.width < 0.0
            || clip.height < 0.0
            || clip.x.abs() > 2_000_000.0
            || clip.y.abs() > 2_000_000.0
            || clip.width > 1_000_000.0
            || clip.height > 1_000_000.0
        {
            return None;
        }
        self.effect_clip = Some(clip);
        Some(self)
    }
    pub fn effect_clip(&self) -> Option<crate::crop_geometry::Rect> {
        self.effect_clip
    }
    /// Compress rounded local Canvas content, mask and wash, back into persistent boxes along with textures.
    pub fn with_effect_mask_scale(mut self, scale: (f32, f32)) -> Option<Self> {
        if self.effect_clip.is_none()
            || ![scale.0, scale.1]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0 && *v <= 1.0)
        {
            return None;
        }
        self.effect_mask_scale = scale;
        Some(self)
    }
    pub fn effect_mask_scale(&self) -> (f32, f32) {
        self.effect_mask_scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logical_frame_is_independent_from_shared_texture_dimensions() {
        let pixels: Pixels = vec![255; 8 * 4 * 4].into();
        let original = BlurImage::new(8, 4, pixels.clone(), 4).unwrap();
        let frame = crate::crop_geometry::Rect {
            x: -2.5,
            y: 3.5,
            width: 4.0,
            height: 8.0,
        };
        let mapped = original.clone().with_frame(frame).unwrap();
        assert_eq!(mapped.frame(), frame);
        assert_eq!((mapped.width(), mapped.height()), (8, 4));
        assert!(mapped.pixels().same_storage(&pixels));
        assert_eq!(original.frame().width, 8.0);
        for bad in [
            crate::crop_geometry::Rect {
                width: 0.0,
                ..frame
            },
            crate::crop_geometry::Rect {
                x: f64::NAN,
                ..frame
            },
            crate::crop_geometry::Rect {
                height: f64::INFINITY,
                ..frame
            },
        ] {
            assert!(original.clone().with_frame(bad).is_none());
        }
    }
    #[test]
    fn fractional_strength_is_preserved_and_invalid_values_are_rejected() {
        let pixels: Pixels = vec![255; 4].into();
        let image = BlurImage::with_strength(1, 1, pixels.clone(), 4.4).unwrap();
        assert_eq!(image.strength(), 4.4);
        assert_eq!(image.sigma(), 4);
        for strength in [f32::NAN, f32::INFINITY, 0.9, 64.1] {
            assert!(BlurImage::with_strength(1, 1, pixels.clone(), strength).is_none());
        }
    }
}
