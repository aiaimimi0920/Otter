//! Bounded cancellable 32x32-tiled premultiplied-BGRA 90-degree integer transpose without color or alpha loss.
use crate::{
    erase_layers::Layers,
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};

const TILE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn90 {
    Clockwise,
    CounterClockwise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidInput,
    Cancelled,
    BudgetExceeded,
}

/// Losslessly transpose `(width, height)` premultiplied BGRA pixels into `(height, width)`.
/// Uses `32 x 32` cache-friendly tiles and checks `cancelled` once per tile row.
pub fn image(
    source: &Pixels,
    size: (u32, u32),
    turn: Turn90,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, Error> {
    let bytes = checked_image_bytes(size.0, size.1).ok_or(Error::InvalidInput)?;
    if source.len() != bytes || size.0 == 0 || size.1 == 0 {
        return Err(Error::InvalidInput);
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    if size == (1, 1) {
        return Ok(source.clone());
    }
    let mut lease = pixels::reserve(bytes).ok_or(Error::BudgetExceeded)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(bytes)
        .map_err(|_| Error::BudgetExceeded)?;
    if !lease.grow_to(output.capacity()) {
        return Err(Error::BudgetExceeded);
    }
    output.resize(bytes, 0);

    let (w, h) = (size.0 as usize, size.1 as usize);
    let out_w = h;
    for ty in (0..h).step_by(TILE) {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let y_end = (ty + TILE).min(h);
        for tx in (0..w).step_by(TILE) {
            let x_end = (tx + TILE).min(w);
            for y in ty..y_end {
                let src_row = y * w;
                for x in tx..x_end {
                    let (dx, dy) = match turn {
                        Turn90::Clockwise => (h - 1 - y, x),
                        Turn90::CounterClockwise => (y, w - 1 - x),
                    };
                    let s = (src_row + x) * 4;
                    let d = (dy * out_w + dx) * 4;
                    output[d..d + 4].copy_from_slice(&source[s..s + 4]);
                }
            }
        }
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(Pixels::from_reserved(output, lease))
}

/// Losslessly transpose `(width, height)` premultiplied BGRA pixels into `(height, width)` with an atomic cancel flag.
#[inline(never)]
pub fn image_atomic(
    source: &Pixels,
    size: (u32, u32),
    turn: Turn90,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, Error> {
    image(source, size, turn, crate::blur::cancel_check(cancel))
}

/// Transpose both `base` and optional `annotations` rasters atomically with an atomic cancel flag.
#[inline(never)]
pub fn layers_atomic(
    source: &Layers,
    turn: Turn90,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Layers, Error> {
    if !source.valid() {
        return Err(Error::InvalidInput);
    }
    let base = image_atomic(&source.base, source.size, turn, cancel)?;
    let annotations = source
        .annotations
        .as_ref()
        .map(|pixels| image_atomic(pixels, source.annotation_dimensions(), turn, cancel))
        .transpose()?;
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    Ok(Layers {
        annotation_size: source.annotation_size.map(|(aw, ah)| (ah, aw)),
        size: (source.size.1, source.size.0),
        base,
        annotations,
    })
}

/// Transpose both `base` and optional `annotations` rasters atomically, swapping `(w, h) -> (h, w)`.
pub fn layers(
    source: &Layers,
    turn: Turn90,
    cancelled: impl Fn() -> bool,
) -> Result<Layers, Error> {
    if !source.valid() {
        return Err(Error::InvalidInput);
    }
    let base = image(&source.base, source.size, turn, &cancelled)?;
    let annotations = source
        .annotations
        .as_ref()
        .map(|pixels| image(pixels, source.annotation_dimensions(), turn, &cancelled))
        .transpose()?;
    if cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(Layers {
        annotation_size: source.annotation_size.map(|(aw, ah)| (ah, aw)),
        size: (source.size.1, source.size.0),
        base,
        annotations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern((w, h): (u32, u32)) -> Pixels {
        (0..w * h)
            .flat_map(|i| {
                [
                    (i % 251) as u8,
                    ((i * 7 + 3) % 239) as u8,
                    ((i * 13 + 11) % 229) as u8,
                    ((i % 200) + 55) as u8,
                ]
            })
            .collect::<Vec<_>>()
            .into()
    }

    #[test]
    fn tiled_transpose_is_byte_exact_and_reversible_across_odd_even_and_tile_boundaries() {
        for size in [(1, 1), (1, 7), (9, 1), (3, 5), (32, 32), (33, 65)] {
            let src = pattern(size);
            let cw = image(&src, size, Turn90::Clockwise, || false).unwrap();
            let ccw = image(&src, size, Turn90::CounterClockwise, || false).unwrap();
            let (w, h) = (size.0 as usize, size.1 as usize);
            for y in 0..h {
                for x in 0..w {
                    let s = (y * w + x) * 4;
                    let cw_off = (x * h + (h - 1 - y)) * 4;
                    let ccw_off = ((w - 1 - x) * h + y) * 4;
                    assert_eq!(&cw[cw_off..cw_off + 4], &src[s..s + 4], "{size:?}");
                    assert_eq!(&ccw[ccw_off..ccw_off + 4], &src[s..s + 4], "{size:?}");
                }
            }
            let back = image(&cw, (size.1, size.0), Turn90::CounterClockwise, || false).unwrap();
            assert_eq!(&back[..], &src[..], "CW+CCW roundtrip {size:?}");
            let mut cur = src.clone();
            let mut dim = size;
            for _ in 0..4 {
                cur = image(&cur, dim, Turn90::Clockwise, || false).unwrap();
                dim = (dim.1, dim.0);
            }
            assert_eq!(dim, size);
            assert_eq!(&cur[..], &src[..], "4x CW identity {size:?}");
        }
    }

    #[test]
    fn layers_transpose_swaps_dimensions_and_cancellation_discards_partial_work() {
        let src = Layers {
            annotation_size: Some((8, 4)),
            size: (4, 2),
            base: pattern((4, 2)),
            annotations: Some(pattern((8, 4))),
        };
        let rotated = layers(&src, Turn90::Clockwise, || false).unwrap();
        assert_eq!(rotated.size, (2, 4));
        assert_eq!(rotated.annotation_size, Some((4, 8)));
        let restored = layers(&rotated, Turn90::CounterClockwise, || false).unwrap();
        assert_eq!(restored.size, src.size);
        assert_eq!(restored.annotation_size, src.annotation_size);
        assert_eq!(&restored.base[..], &src.base[..]);
        assert_eq!(
            &restored.annotations.unwrap()[..],
            &src.annotations.as_ref().unwrap()[..]
        );

        let big = pattern((65, 65));
        let checks = std::cell::Cell::new(0usize);
        let res = image(&big, (65, 65), Turn90::Clockwise, || {
            checks.set(checks.get() + 1);
            checks.get() >= 3
        });
        assert_eq!(res, Err(Error::Cancelled));
        assert_eq!(
            image(&src.base, (5, 2), Turn90::Clockwise, || false),
            Err(Error::InvalidInput)
        );
    }
}
