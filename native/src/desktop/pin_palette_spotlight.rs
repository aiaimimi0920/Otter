//! Present a budgeted darkness-only bitmap, never a copy of the pixels below it.
use super::{image::Image, pin_palette_source};
use crate::{
    pixels::{self, Pixels},
    viewport::Viewport,
};
use std::{cell::RefCell, sync::atomic::AtomicBool};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::E_OUTOFMEMORY,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
    },
};

pub(super) fn build(
    labels: &Pixels,
    width: u32,
    height: u32,
    index: usize,
    stop: &AtomicBool,
) -> Result<Image> {
    let (mut bytes, lease) = pin_palette_source::buffer(labels.len() * 4)?;
    // Premultiplied rgba(2, 6, 23, .70). Matching and transparent pixels remain untouched.
    for (row, mask) in labels
        .chunks(width as usize)
        .zip(bytes.chunks_mut(width as usize * 4))
    {
        pin_palette_source::cancelled(stop)?;
        for (&label, pixel) in row.iter().zip(mask.chunks_exact_mut(4)) {
            if label != 255 && label as usize != index {
                pixel.copy_from_slice(&[16, 4, 1, 179]);
            }
        }
    }
    Ok(Image {
        width,
        height,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

pub(super) struct Mask {
    image: Image,
    bounds: [f32; 4],
    gpu: RefCell<Option<Upload>>,
}

struct Upload {
    bitmap: ID2D1Bitmap,
    target: ID2D1RenderTarget,
    _lease: crate::byte_budget::Lease,
}

impl Mask {
    pub(super) fn new(image: Image, bounds: [f32; 4]) -> Self {
        Self {
            image,
            bounds,
            gpu: RefCell::new(None),
        }
    }

    pub(super) unsafe fn present(&self, target: &ID2D1RenderTarget, viewport: Viewport) {
        if let Err(e) = self.draw(target, viewport) {
            eprintln!("native-pin-palette-spotlight: {e}");
        }
    }

    unsafe fn draw(&self, target: &ID2D1RenderTarget, viewport: Viewport) -> Result<()> {
        let mut upload = self.gpu.borrow_mut();
        if upload.as_ref().is_none_or(|u| &u.target != target) {
            upload.take();
            let lease = pixels::reserve(self.image.pixels.len())
                .ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            };
            let (width, height) = (self.image.width, self.image.height);
            let bitmap = target.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(self.image.pixels.as_ptr().cast()),
                width * 4,
                &props,
            )?;
            *upload = Some(Upload {
                bitmap,
                target: target.clone(),
                _lease: lease,
            });
        }
        let [x, y, w, h] = self.bounds;
        let s = viewport.scale;
        let (x, y) = (viewport.origin.x + x * s, viewport.origin.y + y * s);
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w * s,
            bottom: y + h * s,
        };
        target.DrawBitmap(
            &upload.as_ref().expect("mask uploaded").bitmap,
            Some(&rect),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn pin_palette_spotlight_cannot_supply_a_source_pixel() {
    let labels = Pixels::from(vec![0, 1, 255]);
    let stop = AtomicBool::new(false);
    let mask = build(&labels, 3, 1, 1, &stop).unwrap();
    assert_eq!(&*mask.pixels, &[16, 4, 1, 179, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert!(build(&labels, 3, 1, 1, &AtomicBool::new(true)).is_err());
}
