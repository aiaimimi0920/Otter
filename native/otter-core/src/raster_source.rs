//! Effect sources composite base images/transparent raster annotations with source-over; exclude vector effects to prevent recursive sampling.
pub use crate::raster_source_frame::{
    compose_in_frame, compose_in_frame_atomic, compose_in_frame_ref, compose_in_frames,
    compose_in_frames_atomic, compose_in_frames_ref,
};
use crate::{
    blur::BlurError,
    erase_layers::Layers,
    pixels::{self, Pixels},
};

#[inline(never)]
pub fn compose_atomic(
    layers: &Layers,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    compose_ref(layers, &crate::blur::cancel_check(cancel))
}

pub fn compose(layers: &Layers, cancelled: impl Fn() -> bool) -> Result<Pixels, BlurError> {
    compose_ref(layers, &cancelled)
}

#[inline(never)]
pub fn compose_ref(layers: &Layers, cancelled: &dyn Fn() -> bool) -> Result<Pixels, BlurError> {
    if !layers.valid() {
        return Err(BlurError::InvalidInput);
    }
    if layers.annotation_dimensions() != layers.size {
        return crate::raster_source_frame::compose_in_frame_ref(
            layers,
            Some(crate::crop_geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: layers.size.0 as f64,
                height: layers.size.1 as f64,
            }),
            cancelled,
        );
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    let Some(overlay) = layers.annotations.as_ref() else {
        return Ok(layers.base.clone());
    };
    // valid() already binds base-image/same-sized-annotation lengths to pixel dimensions.
    let bytes = layers.base.len();
    let mut lease = pixels::reserve(bytes).ok_or(BlurError::BudgetExceeded)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(bytes)
        .map_err(|_| BlurError::BudgetExceeded)?;
    if !lease.grow_to(output.capacity()) {
        return Err(BlurError::BudgetExceeded);
    }
    // The row kernel skips all-zero blocks, leaving the copied base untouched.
    output.extend_from_slice(&layers.base);
    let stride = layers.size.0 as usize * 4;
    for (target_row, overlay_row) in output
        .chunks_exact_mut(stride)
        .zip(overlay.chunks_exact(stride))
    {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        crate::layer_raster::blend_effect_row(overlay_row, target_row);
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    Ok(Pixels::from_reserved(output, lease))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn effect_rows_preserve_all_alpha_pairs_and_noncanonical_color_bytes() {
        // 8-pixel and 4-pixel blocks plus a scalar tail, with unaligned rows.
        let mut base = Vec::new();
        let mut overlay = Vec::new();
        for alpha in 0..=255u8 {
            for value in 0..=255u8 {
                base.extend([value, !value, value.rotate_left(1), value]);
                overlay.extend([0, value, 255, alpha]);
            }
            base.extend([17, 25, 30, 200].repeat(7));
            overlay.extend([88, 0, 73, 0].repeat(7));
        }
        let layers = Layers {
            size: (263, 256),
            annotation_size: None,
            base: base.clone().into(),
            annotations: Some(overlay.clone().into()),
        };
        let actual = compose(&layers, || false).unwrap();
        for (i, &v) in actual.iter().enumerate() {
            let keep = 255 - u32::from(overlay[i | 3]);
            let expected = u32::from(overlay[i]) + (u32::from(base[i]) * keep + 127) / 255;
            assert_eq!(v, expected.min(255) as u8, "byte {i}");
        }
        let calls = std::cell::Cell::new(0);
        assert!(matches!(
            compose(&layers, || {
                calls.set(calls.get() + 1);
                calls.get() == 257
            }),
            Err(BlurError::Cancelled)
        ));
        assert_eq!(&layers.base[..], base);
    }
    #[test]
    fn premultiplied_overlay_composes_all_channels_and_plain_source_stays_shared() {
        let mut layers = Layers {
            annotation_size: None,
            size: (1, 1),
            base: vec![100, 50, 0, 128].into(),
            annotations: None,
        };
        assert!(compose(&layers, || false)
            .unwrap()
            .same_storage(&layers.base));
        layers.annotations = Some(vec![0, 20, 60, 128].into());
        assert_eq!(&compose(&layers, || false).unwrap()[..], &[50, 45, 60, 192]);
        assert_eq!(&layers.base[..], &[100, 50, 0, 128]);
        assert!(matches!(
            compose(&layers, || true),
            Err(BlurError::Cancelled)
        ));
        layers.annotations = Some(vec![0; 8].into());
        assert!(matches!(
            compose(&layers, || false),
            Err(BlurError::InvalidInput)
        ));
    }
}
