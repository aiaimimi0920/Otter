//! Raster-annotation composition with independent visible boxes; sample directly into effect sources without additional full scaled images.
use crate::{
    blur::BlurError,
    crop_geometry::Rect,
    erase_layers::Layers,
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};

#[inline(never)]
pub fn compose_in_frame_atomic(
    layers: &Layers,
    frame: Option<Rect>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    compose_in_frame_ref(layers, frame, &crate::blur::cancel_check(cancel))
}

#[inline(never)]
pub fn compose_in_frames_atomic(
    layers: &Layers,
    base_projection: Option<crate::image_projection::Projection>,
    annotation_frame: Option<Rect>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    compose_in_frames_ref(
        layers,
        base_projection,
        annotation_frame,
        &crate::blur::cancel_check(cancel),
    )
}

pub fn compose_in_frame(
    layers: &Layers,
    frame: Option<Rect>,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    compose_in_frame_ref(layers, frame, &cancelled)
}

#[inline(never)]
pub fn compose_in_frame_ref(
    layers: &Layers,
    frame: Option<Rect>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Pixels, BlurError> {
    let Some(frame) = frame else {
        return super::raster_source::compose_ref(layers, cancelled);
    };
    let bytes = checked_image_bytes(layers.size.0, layers.size.1).ok_or(BlurError::InvalidInput)?;
    if !layers.valid()
        || !frame.x.is_finite()
        || !frame.y.is_finite()
        || frame.x.abs() > 1_000_000.0
        || frame.y.abs() > 1_000_000.0
        || !frame.width.is_finite()
        || !frame.height.is_finite()
        || frame.width <= 0.0
        || frame.height <= 0.0
        || frame.width > 1_000_000.0
        || frame.height > 1_000_000.0
    {
        return Err(BlurError::InvalidInput);
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    let Some(overlay) = layers.annotations.as_ref() else {
        return Ok(layers.base.clone());
    };
    if layers.annotation_dimensions() == layers.size
        && frame
            == (Rect {
                x: 0.0,
                y: 0.0,
                width: layers.size.0 as f64,
                height: layers.size.1 as f64,
            })
    {
        return super::raster_source::compose_ref(layers, cancelled);
    }
    let mut lease = pixels::reserve(bytes).ok_or(BlurError::BudgetExceeded)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(bytes)
        .map_err(|_| BlurError::BudgetExceeded)?;
    if !lease.grow_to(output.capacity()) {
        return Err(BlurError::BudgetExceeded);
    }
    output.extend_from_slice(&layers.base);
    let (aw, ah) = layers.annotation_dimensions();
    // Sample the whole annotation texture, not the base image's crop.
    let projection = crate::image_projection::Projection {
        source: Rect {
            x: 0.0,
            y: 0.0,
            width: f64::from(aw),
            height: f64::from(ah),
        },
        target: frame,
    };
    crate::raster_projection::sample_into::<true>(
        overlay,
        (aw, ah),
        &mut output,
        layers.size,
        projection,
        cancelled,
    )?;
    Ok(Pixels::from_reserved(output, lease))
}

/// Two independent texture boxes share existing bounded projection/composition, without baking into active base images.
pub fn compose_in_frames(
    layers: &Layers,
    base_projection: Option<crate::image_projection::Projection>,
    annotation_frame: Option<Rect>,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    compose_in_frames_ref(layers, base_projection, annotation_frame, &cancelled)
}

#[inline(never)]
pub fn compose_in_frames_ref(
    layers: &Layers,
    base_projection: Option<crate::image_projection::Projection>,
    annotation_frame: Option<Rect>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Pixels, BlurError> {
    let Some(frame) = base_projection else {
        return compose_in_frame_ref(layers, annotation_frame, cancelled);
    };
    if let Some((x, y)) = frame.density_for(layers.size) {
        let annotation_frame = annotation_frame.map(|r| Rect {
            x: r.x * x,
            y: r.y * y,
            width: r.width * x,
            height: r.height * y,
        });
        return compose_in_frame_ref(layers, annotation_frame, cancelled);
    }
    if !layers.valid() {
        return Err(BlurError::InvalidInput);
    }
    let base = crate::raster_projection::project_region_ref(
        &layers.base,
        layers.size,
        layers.size,
        frame,
        cancelled,
    )?;
    compose_in_frame_ref(
        &Layers {
            base,
            ..layers.clone()
        },
        annotation_frame,
        cancelled,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offset_frame_fits_entire_overlay_and_keeps_outside_base() {
        let layers = Layers {
            annotation_size: None,
            size: (8, 4),
            base: [100, 0, 0, 255].repeat(32).into(),
            annotations: Some(
                (0..32)
                    .flat_map(|i| {
                        if i % 8 < 4 {
                            [0, 0, 128, 128]
                        } else {
                            [0, 128, 0, 128]
                        }
                    })
                    .collect::<Vec<_>>()
                    .into(),
            ),
        };
        let result = compose_in_frame(
            &layers,
            Some(Rect {
                x: 4.0,
                y: 1.0,
                width: 4.0,
                height: 2.0,
            }),
            || false,
        )
        .unwrap();
        assert_eq!(&result[0..4], &[100, 0, 0, 255]);
        assert_eq!(&result[(8 + 4) * 4..(8 + 5) * 4], &[50, 0, 128, 255]);
        assert_eq!(&result[(8 + 7) * 4..(8 + 8) * 4], &[50, 128, 0, 255]);
    }
    #[test]
    fn fractional_frame_clipped_at_canvas_edges_preserves_outside_base() {
        let layers = Layers {
            annotation_size: Some((1, 1)),
            size: (3, 4),
            base: [80, 40, 0, 255].repeat(12).into(),
            annotations: Some(vec![0, 0, 200, 200].into()),
        };
        let frame = Rect {
            x: -0.5,
            y: 2.5,
            width: 1.0,
            height: 2.0,
        };
        let output = compose_in_frame(&layers, Some(frame), || false).unwrap();
        assert_eq!(output.len(), layers.base.len());
        for (index, pixel) in output.chunks_exact(4).enumerate() {
            assert_eq!(
                pixel,
                match index {
                    6 => &[64, 32, 50, 255],
                    9 => &[49, 24, 100, 255],
                    _ => &[80, 40, 0, 255],
                }
            );
        }
        let outside = Rect { y: -2.0, ..frame };
        let output = compose_in_frame(&layers, Some(outside), || false).unwrap();
        assert_eq!(&output[..], &layers.base[..]);
    }

    #[test]
    fn fractional_edges_use_coverage_and_cancel_is_atomic() {
        let layers = Layers {
            annotation_size: None,
            size: (2, 2),
            base: vec![0; 16].into(),
            annotations: Some(vec![255; 16].into()),
        };
        let frame = Some(Rect {
            x: 0.5,
            y: 0.5,
            width: 1.0,
            height: 1.0,
        });
        assert_eq!(
            &compose_in_frame(&layers, frame, || false).unwrap()[..],
            &[64; 16]
        );
        assert!(matches!(
            compose_in_frame(&layers, frame, || true),
            Err(BlurError::Cancelled)
        ));
        assert_eq!(&layers.base[..], &[0; 16]);
    }
}
