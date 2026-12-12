//! Restored base images and annotations share logical coordinates; preserve separate layers and independent erasing.
use super::*;
use crate::{crop_geometry::Size, erase_layers::Layers, pixels::Pixels};

#[derive(Hash, PartialEq, Eq)]
struct Fit {
    owner: usize,
    source: (u32, u32),
    frame: (u64, u64),
}

// Ordinary contain-fit only. Crops and already rasterized working grids have
// different sampling rules. Keep the input owner alive for each address key.
#[derive(Default)]
pub(in crate::desktop) struct ProjectedBases(HashMap<Fit, (Pixels, Pixels)>);

impl ProjectedBases {
    pub(in crate::desktop) fn prepare(
        &mut self,
        images: &Images,
        frame: Size,
        cancel: &AtomicBool,
    ) -> Result<Option<Layers>> {
        check(cancel)?;
        let Some(source) = images.source.as_ref() else {
            return images.prepare_editor_layers(frame, cancel);
        };
        if frame.width == f64::from(source.width) && frame.height == f64::from(source.height) {
            return images.prepare_editor_layers(frame, cancel);
        }
        // Fractional frame sizes can round to the same grid but give different coverage.
        let key = Fit {
            owner: source.pixels.as_ptr() as usize,
            source: (source.width, source.height),
            frame: (frame.width.to_bits(), frame.height.to_bits()),
        };
        if let Some((_, base)) = self.0.get(&key) {
            let size = (frame.width.ceil() as u32, frame.height.ceil() as u32);
            return images.assemble_layers(size, base.clone(), cancel);
        }
        let layers = images.prepare_editor_layers(frame, cancel)?;
        if let Some(layers) = &layers {
            self.0
                .try_reserve(1)
                .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot cache restored base"))?;
            self.0
                .insert(key, (source.pixels.clone(), layers.base.clone()));
        }
        Ok(layers)
    }
}

impl Images {
    pub fn prepare_editor_layers(
        &self,
        frame: Size,
        cancel: &AtomicBool,
    ) -> Result<Option<Layers>> {
        self.prepare_layers(frame, true, false, cancel)
    }

    /// The full cropped source box is not an HWND; retain the document's per-image limit, with projection still constrained by global pixel leases.
    pub fn prepare_full_crop_layers(
        &self,
        crop: crate::crop_geometry::Crop,
        rasterized_source: bool,
        cancel: &AtomicBool,
    ) -> Result<Option<Layers>> {
        if self.pin_layers.is_some() {
            check(cancel)?;
            return self.raster_layers();
        }
        self.prepare_layers(crop.source, false, rasterized_source, cancel)
    }

    pub fn prepare_rasterized_full_layers(
        &self,
        frame: Size,
        cancel: &AtomicBool,
    ) -> Result<Option<Layers>> {
        check(cancel)?;
        // The full window keeps the normal restore limits. Only pixel density
        // may differ, and the stored PNG is already admitted on its own grid.
        let size = (frame.width.ceil() as u32, frame.height.ceil() as u32);
        if !frame.width.is_finite()
            || !frame.height.is_finite()
            || frame.width <= 0.
            || frame.height <= 0.
            || size.0 > 8192
            || size.1 > 8192
            || u64::from(size.0) * u64::from(size.1) > 16_777_216
            || self.source.is_none()
        {
            return Err(Error::new(
                E_INVALIDARG,
                "Invalid restored full working grid",
            ));
        }
        self.raster_layers()
    }

    fn prepare_layers(
        &self,
        frame: Size,
        window_aligned: bool,
        rasterized_source: bool,
        cancel: &AtomicBool,
    ) -> Result<Option<Layers>> {
        check(cancel)?;
        let size = if window_aligned {
            (frame.width.ceil() as u32, frame.height.ceil() as u32)
        } else {
            frame
                .crop_raster_size()
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid restored editor frame"))?
        };
        if !frame.width.is_finite()
            || !frame.height.is_finite()
            || frame.width <= 0.0
            || frame.height <= 0.0
            || (window_aligned
                && (size.0 > 8192
                    || size.1 > 8192
                    || u64::from(size.0) * u64::from(size.1) > 16_777_216))
            || crate::viewport::checked_image_bytes(size.0, size.1).is_none()
        {
            return Err(Error::new(E_INVALIDARG, "Invalid restored editor frame"));
        }
        let Some(source) = self.source.as_ref() else {
            if self.rasterized_annotations.is_some() || rasterized_source {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Restored annotation layer has no base frame",
                ));
            }
            return Ok(None);
        };
        let width = source.width as f64;
        let height = source.height as f64;
        let (grid_w, grid_h) = (f64::from(size.0), f64::from(size.1));
        let placement = if rasterized_source {
            // The previously saved grid already includes contain padding. Resample
            // the entire frame, not a new contain fit that narrows it on every reopen.
            crate::crop_geometry::Rect {
                x: 0.,
                y: 0.,
                width: grid_w,
                height: grid_h,
            }
        } else {
            let scale = (frame.width / width).min(frame.height / height);
            let (mut x, mut y) = (
                (frame.width - width * scale) / 2.,
                (frame.height - height * scale) / 2.,
            );
            let (mut w, mut h) = (width * scale, height * scale);
            // Contain in logical space first; rounding the raster dimensions
            // must not change the letterbox or the image aspect on screen.
            if !window_aligned && (frame.width.ceil(), frame.height.ceil()) != (grid_w, grid_h) {
                x *= grid_w / frame.width;
                w *= grid_w / frame.width;
                y *= grid_h / frame.height;
                h *= grid_h / frame.height;
            }
            crate::crop_geometry::Rect {
                x,
                y,
                width: w,
                height: h,
            }
        };
        let base = crate::raster_projection::project(
            &source.pixels,
            (source.width, source.height),
            size,
            placement,
            || cancel.load(Ordering::Acquire),
        )
        .map_err(|error| {
            Error::new(
                match error {
                    crate::blur::BlurError::Cancelled => E_ABORT,
                    crate::blur::BlurError::BudgetExceeded => E_OUTOFMEMORY,
                    _ => E_INVALIDARG,
                },
                "Cannot prepare restored editor base",
            )
        })?;
        self.assemble_layers(size, base, cancel)
    }

    fn assemble_layers(
        &self,
        size: (u32, u32),
        base: Pixels,
        cancel: &AtomicBool,
    ) -> Result<Option<Layers>> {
        let layers = Layers {
            size,
            base,
            annotation_size: self
                .rasterized_annotations
                .as_ref()
                .map(|image| (image.width, image.height)),
            annotations: self
                .rasterized_annotations
                .as_ref()
                .map(|image| image.pixels.clone()),
        };
        if !layers.valid() {
            return Err(Error::new(
                E_INVALIDARG,
                "Invalid restored annotation layer",
            ));
        }
        check(cancel)?;
        Ok(Some(layers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crop_geometry::{Crop, Rect};

    fn fixture() -> Images {
        Images {
            pin_layers: None,
            sticker: Default::default(),
            accept_upstream: true,
            capture_original: None,
            unit: UnitId::parse("u").unwrap(),
            source: Some(Image {
                width: 8,
                height: 4,
                pixels: vec![255; 128].into(),
            }),
            preview: Some(Image {
                width: 2,
                height: 2,
                pixels: vec![0; 16].into(),
            }),
            rasterized_annotations: Some(Image {
                width: 2,
                height: 2,
                pixels: vec![128; 16].into(),
            }),
            restored_preview_locked: false,
        }
    }

    #[test]
    fn projected_base_reuse_requires_exact_fit_and_owner_and_releases_after_batch() {
        let cancel = AtomicBool::new(false);
        let images = fixture();
        let mut cache = ProjectedBases::default();
        let frame = Size {
            width: 12.25,
            height: 8.0,
        };
        let first = cache.prepare(&images, frame, &cancel).unwrap().unwrap();
        let same = cache.prepare(&images, frame, &cancel).unwrap().unwrap();
        assert!(first.base.same_storage(&same.base));
        let other = cache.prepare(&fixture(), frame, &cancel).unwrap().unwrap();
        assert!(!first.base.same_storage(&other.base));
        let different = Size {
            width: 12.75,
            ..frame
        };
        let second = cache.prepare(&images, different, &cancel).unwrap().unwrap();
        assert_eq!(first.size, second.size);
        assert_ne!(first.base, second.base);
        assert_eq!(
            second.base,
            images
                .prepare_editor_layers(different, &cancel)
                .unwrap()
                .unwrap()
                .base
        );
        cancel.store(true, Ordering::Release);
        assert_eq!(
            cache.prepare(&images, frame, &cancel).err().unwrap().code(),
            E_ABORT
        );
        let owner = first.base.downgrade();
        drop((first, same, cache));
        assert!(owner.upgrade().is_none());
    }

    #[test]
    fn crop_keeps_full_base_and_independent_visible_overlay() {
        let images = fixture();
        let crop = Crop {
            rect: Rect {
                x: 3.0,
                y: 1.0,
                width: 2.0,
                height: 2.0,
            },
            source: Size {
                width: 8.0,
                height: 4.0,
            },
        };
        let cancel = AtomicBool::new(false);
        let layers = images
            .prepare_full_crop_layers(crop, false, &cancel)
            .unwrap()
            .unwrap();
        assert_eq!(layers.size, (8, 4));
        assert!(layers
            .base
            .same_storage(&images.source.as_ref().unwrap().pixels));
        let annotations = layers.annotations.as_ref().unwrap();
        assert!(annotations.same_storage(&images.rasterized_annotations.as_ref().unwrap().pixels));
        assert_eq!(layers.annotation_dimensions(), (2, 2));
        assert!(layers.valid());
        cancel.store(true, Ordering::Release);
        assert_eq!(
            images
                .prepare_full_crop_layers(crop, false, &cancel)
                .err()
                .unwrap()
                .code(),
            E_ABORT
        );
    }
}
