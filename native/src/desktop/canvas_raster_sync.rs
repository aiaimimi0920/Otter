//! Transactional static uploads; only animation presentation opts into in-place texture updates.
use super::*;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "animated_pin_render_tests.rs"]
mod tests;

pub(in crate::desktop) fn matches(
    stored: &Option<Bitmap>,
    pixels: Option<&Pixels>,
    size: (u32, u32),
) -> bool {
    match (stored, pixels) {
        (None, None) => true,
        (Some(stored), Some(pixels)) => stored.size == size && stored.pixels.same_storage(pixels),
        _ => false,
    }
}

pub(in crate::desktop) unsafe fn upload(
    target: &ID2D1RenderTarget,
    pixels: Option<&Pixels>,
    size: (u32, u32),
) -> Result<Option<Bitmap>> {
    pixels
        .map(|pixels| {
            if crate::viewport::checked_image_bytes(size.0, size.1) != Some(pixels.len()) {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Invalid raster texture dimensions",
                ));
            }
            let bitmap = target.CreateBitmap(
                D2D_SIZE_U {
                    width: size.0,
                    height: size.1,
                },
                Some(pixels.as_ptr().cast()),
                size.0 * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )?;
            Ok(Bitmap {
                pixels: pixels.clone(),
                size,
                bitmap,
            })
        })
        .transpose()
}

impl Resources {
    pub(in crate::desktop) unsafe fn sync_animation(
        &mut self,
        target: &ID2D1RenderTarget,
        image: Option<&Image>,
        editor: &Editor,
        animated: bool,
    ) -> Result<()> {
        if animated {
            let layers = editor.layers();
            let annotations = layers.and_then(|l| l.annotations.as_ref());
            let annotation_size = layers.map_or((0, 0), Layers::annotation_dimensions);
            let size = image.map_or((0, 0), |i| (i.width, i.height));
            if matches(&self.annotations, annotations, annotation_size) {
                if let (Some(stored), Some(image)) =
                    (self.base.as_mut().filter(|b| b.size == size), image)
                {
                    if !stored.pixels.same_storage(&image.pixels) {
                        if crate::viewport::checked_image_bytes(size.0, size.1)
                            != Some(image.pixels.len())
                        {
                            return Err(Error::new(
                                E_INVALIDARG,
                                "Invalid replacement texture dimensions",
                            ));
                        }
                        stored.bitmap.CopyFromMemory(
                            None,
                            image.pixels.as_ptr().cast(),
                            size.0 * 4,
                        )?;
                        stored.pixels = image.pixels.clone();
                    }
                    return Ok(());
                }
            }
        }
        self.sync_frame(target, image, Some(editor))
    }

    pub(in crate::desktop) unsafe fn sync_frame(
        &mut self,
        target: &ID2D1RenderTarget,
        image: Option<&Image>,
        editor: Option<&Editor>,
    ) -> Result<()> {
        let layers = editor.and_then(Editor::layers);
        self.sync_sized(
            target,
            image,
            layers.and_then(|l| l.annotations.as_ref()),
            layers.map_or((0, 0), Layers::annotation_dimensions),
        )
    }

    #[cfg(test)]
    pub(in crate::desktop) unsafe fn sync(
        &mut self,
        target: &ID2D1RenderTarget,
        image: Option<&Image>,
        annotations: Option<&Pixels>,
    ) -> Result<()> {
        self.sync_sized(
            target,
            image,
            annotations,
            image.map_or((0, 0), |i| (i.width, i.height)),
        )
    }

    pub(in crate::desktop) unsafe fn sync_sized(
        &mut self,
        target: &ID2D1RenderTarget,
        image: Option<&Image>,
        annotations: Option<&Pixels>,
        annotation_size: (u32, u32),
    ) -> Result<()> {
        let size = image.map_or((0, 0), |i| (i.width, i.height));
        let base = image.map(|i| &i.pixels);
        let base_changed = !matches(&self.base, base, size);
        let annotations_changed = !matches(&self.annotations, annotations, annotation_size);
        // Both uploads must succeed before either old layer is released.
        let new_base = if base_changed {
            upload(target, base, size)?
        } else {
            None
        };
        let new_annotations = if annotations_changed {
            upload(target, annotations, annotation_size)?
        } else {
            None
        };
        if base_changed {
            self.base = new_base;
        }
        if annotations_changed {
            self.annotations = new_annotations;
        }
        Ok(())
    }
}
