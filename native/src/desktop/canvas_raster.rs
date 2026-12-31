//! Target-private raster resources; update each layer by shared identity without recreating render targets or other effect caches.
use super::*;
use crate::{erase_layers::Layers, pixels::Pixels};
use windows::{
    core::Error,
    Win32::{Foundation::E_INVALIDARG, Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM},
};
#[path = "canvas_raster_projection.rs"]
mod projection;
#[path = "canvas_raster_sync.rs"]
mod sync;
pub(super) use sync::{matches, upload};

pub(super) fn editor(image: Option<&Image>) -> Result<Editor> {
    image
        .map(|image| {
            Editor::with_layers(Layers {
                annotation_size: None,
                size: (image.width, image.height),
                base: image.pixels.clone(),
                annotations: None,
            })
            .map_err(|_| Error::new(E_INVALIDARG, "Invalid raster document"))
        })
        .unwrap_or_else(|| Ok(Editor::default()))
}

impl Canvas {
    /// Update the compatibility host image view; share CPU pixels and synchronize GPU layers independently on the next paint.
    pub(in crate::desktop) fn sync_raster_source(&mut self) {
        if self
            .capture_source
            .as_ref()
            .is_some_and(|(stamp, _)| !stamp.same_document(&self.editor))
        {
            self.capture_source = None;
        }
        if self
            .minified_source
            .as_ref()
            .is_some_and(|source| !source.belongs_to(&self.editor))
        {
            self.minified_source = None;
        }
        let Some(layers) = self.editor.layers() else {
            self.image = None;
            self.blur_ready = None;
            return;
        };
        if self
            .blur_ready
            .as_ref()
            .is_some_and(|(source, _, frame, base_projection)| {
                !source.same_storage(layers)
                    || *frame != self.editor.annotation_frame()
                    || *base_projection != self.editor.raster_base_projection()
            })
        {
            self.blur_ready = None;
        }
        if self.image.as_ref().is_some_and(|image| {
            (image.width, image.height) == layers.size && image.pixels.same_storage(&layers.base)
        }) {
            return;
        }
        self.image = Some(Image {
            width: layers.size.0,
            height: layers.size.1,
            pixels: layers.base.clone(),
        });
        self.blur_ready = None;
    }
}

/// Keep the base projection and annotation clip in the same viewport for local and mirrored pins.
pub(super) struct Geometry {
    pub(super) base: D2D_RECT_F,
    pub(super) clip: D2D_RECT_F,
    pub(super) projection: Option<crate::image_projection::Projection>,
}
impl Geometry {
    pub(super) fn new(image: &Image, editor: Option<&Editor>, viewport: Viewport) -> Self {
        let Viewport { origin, scale, .. } = viewport;
        let to_display = |r: crate::crop_geometry::Rect| D2D_RECT_F {
            left: origin.x + r.x as f32 * scale,
            top: origin.y + r.y as f32 * scale,
            right: origin.x + (r.x + r.width) as f32 * scale,
            bottom: origin.y + (r.y + r.height) as f32 * scale,
        };
        let projection = editor.and_then(Editor::raster_base_projection);
        let base = projection.map_or_else(
            || D2D_RECT_F {
                left: origin.x,
                top: origin.y,
                right: origin.x + image.width as f32 * scale,
                bottom: origin.y + image.height as f32 * scale,
            },
            |mapping| to_display(mapping.target),
        );
        let clip = editor
            .and_then(Editor::annotation_frame)
            .map_or(base, to_display);
        Self {
            base,
            clip,
            projection,
        }
    }
}

pub(super) struct Bitmap {
    pixels: Pixels,
    size: (u32, u32),
    pub(super) bitmap: ID2D1Bitmap,
}
#[derive(Default)]
pub(super) struct Resources {
    pub(super) pixel_geometry: Option<crate::desktop::pin_pixel_grid_paint::Geometry>,
    pub(super) pixel_view: otter_core::pin_pixel_view::PixelViewConfig,
    base: Option<Bitmap>,
    annotations: Option<Bitmap>,
    preview: crate::desktop::erase_preview::Cache,
}

use crate::desktop::{
    annotations::{self, magnifier::Pass},
    effect_cache, frame_style_draw,
    translation_export_bake::Frozen,
};

impl super::Target {
    pub(super) unsafe fn sync_local(
        &mut self,
        editor: &Editor,
        base: Option<&Image>,
        translation: Option<&Frozen>,
        keep_translated_effects: bool,
        animated: bool,
    ) -> Result<()> {
        if let Some(translation) = translation {
            if !self
                .translation_effects
                .as_ref()
                .is_some_and(|(key, stamp, _)| key == translation && stamp.matches(editor))
            {
                self.translation_effects = None;
                let effects =
                    crate::desktop::export::source_resolution::source_blur::prepare_translation(
                        translation,
                        editor,
                        None,
                        &false.into(),
                    )?;
                self.translation_effects =
                    Some((translation.clone(), editor.document_stamp(), effects));
            }
        } else if !keep_translated_effects {
            self.translation_effects = None;
        }
        self.raster.sync_animation(
            self.surface.resource_target(),
            translation.map(|t| &t.0.base).or(base),
            editor,
            animated,
        )
    }
}

pub(super) struct Local<'a> {
    pub target: &'a ID2D1RenderTarget,
    pub brush: &'a ID2D1SolidColorBrush,
    pub editor: &'a Editor,
    pub viewport: Viewport,
    pub translation: Option<&'a Frozen>,
}

impl Local<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw(
        self,
        image: &Image,
        erasing: Option<&crate::erase_job::Request>,
        frame: &frame_style_draw::Frame,
        raster: &mut Resources,
        effects: &mut effect_cache::Cache,
        preview: annotations::Preview<'_>,
        pass: Pass<'_>,
    ) -> Result<()> {
        let Self {
            target,
            brush,
            editor,
            viewport,
            translation,
        } = self;
        let Geometry {
            base,
            clip,
            projection,
        } = Geometry::new(image, Some(editor), viewport);
        let erasing = erasing.filter(|request| {
            request.revision == editor.revision()
                && editor
                    .layers()
                    .is_some_and(|layers| layers.same_storage(&request.source))
        });
        let _clipped = crate::desktop::render_frame::Clip::push(target, &clip);
        let border = || frame.border_over_clip(target, &clip);
        annotations::draw_scene(
            target,
            brush,
            editor,
            viewport,
            preview,
            effects,
            pass,
            Some(annotations::RasterScene {
                source: if erasing.is_none() && translation.is_none() {
                    annotations::sampling::layers(editor)
                } else {
                    None
                },
                opacity: 1.0,
                allow_blur: erasing.is_none(),
                individual_planes: erasing.is_none()
                    && translation.is_none()
                    && projection.is_none(),
                sharp: &mut |with_border| {
                    raster.draw_interleaved(
                        target,
                        &base,
                        &clip,
                        erasing,
                        (viewport, projection),
                        || {
                            if let Some(t) = translation {
                                t.0.draw(target, brush, viewport, 1.)?;
                            }
                            if with_border {
                                border()
                            } else {
                                Ok(())
                            }
                        },
                    )
                },
                border: &mut || border(),
            }),
        )
    }
}

impl Resources {
    #[cfg(test)]
    pub(super) unsafe fn draw(
        &self,
        target: &ID2D1RenderTarget,
        rect: &D2D_RECT_F,
        annotation_rect: &D2D_RECT_F,
    ) {
        for (layer, destination) in [(&self.base, rect), (&self.annotations, annotation_rect)] {
            let Some(layer) = layer else {
                continue;
            };
            target.DrawBitmap(
                &layer.bitmap,
                Some(destination),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
    #[cfg(test)]
    pub(super) unsafe fn draw_erasing(
        &mut self,
        target: &ID2D1RenderTarget,
        rect: &D2D_RECT_F,
        annotation_rect: &D2D_RECT_F,
        request: Option<&crate::erase_job::Request>,
        viewport: Viewport,
    ) -> Result<()> {
        self.draw_erasing_projected(target, rect, annotation_rect, request, viewport, None)
    }
    #[cfg(test)]
    pub(super) unsafe fn draw_erasing_projected(
        &mut self,
        target: &ID2D1RenderTarget,
        rect: &D2D_RECT_F,
        annotation_rect: &D2D_RECT_F,
        request: Option<&crate::erase_job::Request>,
        viewport: Viewport,
        mapping: Option<crate::image_projection::Projection>,
    ) -> Result<()> {
        self.draw_interleaved(
            target,
            rect,
            annotation_rect,
            request,
            (viewport, mapping),
            || Ok(()),
        )
    }
    pub(super) unsafe fn draw_interleaved(
        &mut self,
        target: &ID2D1RenderTarget,
        rect: &D2D_RECT_F,
        annotation_rect: &D2D_RECT_F,
        request: Option<&crate::erase_job::Request>,
        projection: (Viewport, Option<crate::image_projection::Projection>),
        between: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let (viewport, mapping) = projection;
        let Some(request) = request else {
            self.preview.clear();
            if let Some(base) = &self.base {
                self.pixel_geometry =
                    projection::draw(target, base, rect, mapping, viewport, self.pixel_view)?;
            }
            between()?;
            if let Some(layer) = &self.annotations {
                projection::draw(
                    target,
                    layer,
                    annotation_rect,
                    None,
                    viewport,
                    Default::default(),
                )?;
            }
            return Ok(());
        };
        let bounds = D2D_RECT_F {
            left: rect.left.min(annotation_rect.left),
            top: rect.top.min(annotation_rect.top),
            right: rect.right.max(annotation_rect.right),
            bottom: rect.bottom.max(annotation_rect.bottom),
        };
        let mask = self.preview.geometry(target, &bounds, request, viewport)?;
        // Match the commit kernel: erase each layer separately, then source-over. Compositing before masking incorrectly weakens two-layer soft edges.
        let mut between = Some(between);
        for (i, (bitmap, erase, destination, projection)) in [
            (
                &self.base,
                request.mode == crate::erase_layers::Mode::Content,
                rect,
                mapping,
            ),
            (&self.annotations, true, annotation_rect, None),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 1 {
                between.take().unwrap()()?;
            }
            let Some(bitmap) = bitmap else {
                continue;
            };
            let _layer = erase.then(|| {
                crate::desktop::annotation_opacity::push_mask(target, bounds, mask.clone())
            });
            let geometry = projection::draw(
                target,
                bitmap,
                destination,
                projection,
                viewport,
                if i == 0 {
                    self.pixel_view
                } else {
                    Default::default()
                },
            )?;
            if i == 0 {
                self.pixel_geometry = geometry;
            }
        }
        Ok(())
    }
}

impl Canvas {
    pub(in crate::desktop) fn pixel_geometry(
        &self,
    ) -> Option<crate::desktop::pin_pixel_grid_paint::Geometry> {
        self.target.as_ref()?.raster.pixel_geometry
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_crisp_pixel_tests.rs"]
mod crisp_pixel_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_raster_tests.rs"]
mod tests;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_raster_bounded_tests.rs"]
mod bounded_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "erase_blend_tests.rs"]
mod erase_blend_tests;
