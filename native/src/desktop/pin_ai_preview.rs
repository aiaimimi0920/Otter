//! Sample the same immutable video-independent buffers used for submit/adopt.
//! Only the on-pin overlay needs a full-resolution composite. Per-layer
//! previews stay small and every allocation uses the shared pixel budget.
use super::*;
use crate::desktop::pin_palette_source::buffer;

pub(super) struct Picture {
    pub image: Image,
    pub preview: Image,
    pub selection: Option<Image>,
}

impl Picture {
    pub fn capture(source: Source, mask: Option<&Pixels>, stop: &Cancel) -> Task<Self> {
        let image = source.compose(stop.flag()).map_err(|_| Fault::Limit)?;
        let size = (image.width, image.height);
        if size.0.max(size.1) > MAX_SIDE
            || size.0.min(size.1) == 0
            || mask.is_some_and(|m| m.len() != image.pixels.len())
        {
            return Err(Fault::Limit);
        }
        let single = std::slice::from_ref(&image.pixels);
        let preview = sample(single, size, None, stop)?;
        let selection = mask
            .map(|m| sample(single, size, Some(m), stop))
            .transpose()?;
        Ok(Picture {
            image,
            preview,
            selection,
        })
    }
}

pub(super) struct Results {
    pub full: Image,
    pub thumbnails: Vec<Image>,
}

pub(super) fn results(candidate: &Candidate, stop: &Cancel) -> Task<Results> {
    let (w, h) = candidate.size;
    let full = render(&candidate.images, candidate.size, [w, h], None, stop)?;
    let mut images = vec![sample(&candidate.images, candidate.size, None, stop)?];
    if candidate.images.len() > 1 {
        for layer in &candidate.images {
            images.push(sample(
                std::slice::from_ref(layer),
                candidate.size,
                None,
                stop,
            )?);
        }
    }
    Ok(Results {
        full,
        thumbnails: images,
    })
}

fn sample(
    images: &[Pixels],
    (width, height): (u32, u32),
    selection: Option<&Pixels>,
    stop: &Cancel,
) -> Task<Image> {
    let target = paint::fit([width, height], [640, 420]);
    render(images, (width, height), target, selection, stop)
}

fn render(
    images: &[Pixels],
    (width, height): (u32, u32),
    [w, h]: [u32; 2],
    selection: Option<&Pixels>,
    stop: &Cancel,
) -> Task<Image> {
    let (mut bytes, lease) = buffer((w * h * 4) as usize).map_err(|_| Fault::Limit)?;
    for (y, row) in bytes.chunks_exact_mut(w as usize * 4).enumerate() {
        if stop.is_stopped() {
            return Err(Fault::Stopped);
        }
        let start = (y as u32 * height / h) * width;
        for (x, dst) in row.chunks_exact_mut(4).enumerate() {
            let offset = ((start + x as u32 * width / w) * 4) as usize;
            let checker = if ((x / 10) + (y / 10)) % 2 == 0 {
                180
            } else {
                216
            };
            dst.copy_from_slice(&[checker, checker, checker, 255]);
            for image in images {
                over(dst, &image[offset..offset + 4]);
            }
            if selection.is_some_and(|m| m[offset + 3] == 0) {
                over(dst, &[90, 90, 0, 100]);
            }
        }
    }
    Ok(Image {
        width: w,
        height: h,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

fn over(dst: &mut [u8], src: &[u8]) {
    let inv = 255 - u16::from(src[3]);
    for i in 0..3 {
        dst[i] = src[i].saturating_add(((u16::from(dst[i]) * inv + 127) / 255) as u8);
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests {
    use super::*;
    #[test]
    fn full_size_overlay_and_thumbnails_are_independent_from_adopted_pixels() {
        let candidate = Candidate {
            kind: Kind::ExtractAndFill,
            size: (2, 1),
            images: vec![
                Pixels::from(vec![40, 100, 20, 255, 0, 0, 0, 0]),
                Pixels::from(vec![20, 0, 0, 128, 0, 0, 0, 0]),
            ],
            new_pin: false,
        };
        let result = results(&candidate, &Cancel::new()).unwrap();
        assert_eq!((result.full.width, result.full.height), (2, 1));
        assert_eq!(&*result.full.pixels, &[40, 50, 10, 255, 180, 180, 180, 255]);
        assert_eq!(result.thumbnails.len(), 3);
        assert_eq!(&*candidate.images[1], &[20, 0, 0, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn preview_preserves_order_and_does_not_bake_mask_into_the_source() {
        let layers = [
            Pixels::from(vec![40, 100, 20, 255]),
            Pixels::from(vec![20, 0, 0, 128]),
        ];
        let stop = Cancel::new();
        let plain = sample(&layers, (1, 1), None, &stop).unwrap();
        assert_eq!(&plain.pixels[..4], &[40, 50, 10, 255]);
        let selected = sample(&layers, (1, 1), Some(&Pixels::from(vec![0; 4])), &stop).unwrap();
        assert_ne!(&selected.pixels[..4], &plain.pixels[..4]);
        assert_eq!(&layers[0][..], &[40, 100, 20, 255]);
        stop.cancel();
        assert!(matches!(
            sample(&layers, (1, 1), None, &stop),
            Err(Fault::Stopped)
        ));
    }
}
