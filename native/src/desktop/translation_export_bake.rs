//! Freeze only thread-safe backdrop/glyph data. Export never consumes the HUD or an EDIT control.
use super::{
    image::Image,
    translation_blocks::Blocks,
    translation_layer_paint as paint,
    translation_overrides::{Mode, TranslationOverrides},
};
use crate::{crop_geometry::Rect, image_projection::Projection, pixels};
use otter_core::{
    translation_block_layout::PixelRect, translation_color_fit::Rgb,
    translation_inpaint::inpaint_block,
};
use std::sync::Arc;
use windows::{
    core::Result,
    Win32::{
        Foundation::E_OUTOFMEMORY,
        Graphics::Direct2D::{ID2D1RenderTarget, ID2D1SolidColorBrush},
    },
};

#[derive(Clone)]
pub(super) struct Frozen(pub(super) Arc<Data>);

impl std::fmt::Debug for Frozen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranslationOutput")
            .field("blocks", &self.0.blocks.len())
            .finish()
    }
}

impl PartialEq for Frozen {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub(super) struct Data {
    pub(super) base: Image,
    theme: Arc<Vec<Theme>>,
    pub(super) blocks: Vec<Arc<Rendered>>,
    pub(super) map: Map,
    pub(super) identity: Arc<()>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Map {
    pub(super) origin: [f32; 2],
    pub(super) scale: [f32; 2],
}

impl Map {
    pub(super) fn new(projection: Option<Projection>) -> Self {
        let Some(p) = projection else {
            return Self {
                origin: [0.; 2],
                scale: [1.; 2],
            };
        };
        let sx = p.target.width / p.source.width;
        let sy = p.target.height / p.source.height;
        Self {
            origin: [
                (p.target.x - p.source.x * sx) as f32,
                (p.target.y - p.source.y * sy) as f32,
            ],
            scale: [sx as f32, sy as f32],
        }
    }

    pub(super) fn pixel_region(self, rect: Rect) -> Rect {
        let [x, y] = self.origin.map(f64::from);
        let [sx, sy] = self.scale.map(f64::from);
        Rect {
            x: (rect.x - x) / sx,
            y: (rect.y - y) / sy,
            width: rect.width / sx,
            height: rect.height / sy,
        }
    }
}

#[derive(Debug)]
pub(super) struct Rendered {
    pub(super) text: String,
    pub(super) glyphs: Arc<paint::Glyphs>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Theme {
    pub(super) paper: Rgb,
    pub(super) ink: Rgb,
}

impl Data {
    pub(super) fn prepare(
        image: &Image,
        blocks: &Blocks,
        map: Map,
        overrides: Option<&TranslationOverrides>,
    ) -> Result<Self> {
        Self::prepare_cancellable(
            image,
            blocks,
            map,
            overrides,
            crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
        )
    }

    pub(super) fn prepare_cancellable(
        image: &Image,
        blocks: &Blocks,
        map: Map,
        overrides: Option<&TranslationOverrides>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self> {
        let check = || {
            if cancelled() {
                Err(windows::core::Error::from(
                    windows::Win32::Foundation::E_ABORT,
                ))
            } else {
                Ok(())
            }
        };
        check()?;
        let lease = pixels::reserve(image.pixels.len()).ok_or(E_OUTOFMEMORY)?;
        let mut base = image.pixels.to_vec();
        let mut theme = Vec::with_capacity(blocks.items.len());
        let frost = overrides.is_some_and(|o| o.mode() == Mode::FrostedOverlay);
        for item in &blocks.items {
            check()?;
            if blocks.ocr_only && overrides.and_then(|o| o.edit(item.index)).is_none() {
                theme.push(Theme {
                    paper: [15, 23, 42],
                    ink: [247, 248, 239],
                });
                continue;
            }
            let patch = inpaint_block(&image.pixels, (image.width, image.height), item.rect, frost)
                .map_err(|_| windows::core::Error::from(E_OUTOFMEMORY))?;
            replace(&mut base, image.width as usize, patch.rect, &patch.pixels);
            theme.push(Theme {
                paper: patch.background,
                ink: patch.ink,
            });
        }
        let mut result = Self {
            base: Image {
                width: image.width,
                height: image.height,
                pixels: pixels::Pixels::from_reserved(base, lease),
            },
            theme: Arc::new(theme),
            blocks: Vec::new(),
            map,
            identity: Arc::new(()),
        };
        result.blocks = result.layout(blocks, overrides, &check)?;
        Ok(result)
    }

    pub(super) fn restyle(
        &self,
        blocks: &Blocks,
        overrides: Option<&TranslationOverrides>,
    ) -> Result<Self> {
        Ok(Self {
            base: self.base.clone(),
            theme: self.theme.clone(),
            map: self.map,
            blocks: self.layout(blocks, overrides, &|| Ok(()))?,
            identity: Arc::new(()),
        })
    }

    #[inline(never)]
    fn layout(
        &self,
        blocks: &Blocks,
        overrides: Option<&TranslationOverrides>,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<Vec<Arc<Rendered>>> {
        let mut out = Vec::with_capacity(blocks.items.len().min(self.theme.len()));
        for (position, (item, theme)) in blocks.items.iter().zip(self.theme.iter()).enumerate() {
            check()?;
            let edit = overrides.and_then(|o| o.edit(item.index));
            if blocks.ocr_only && edit.is_none() {
                out.push(Arc::new(Rendered {
                    text: item.machine.clone(),
                    glyphs: Arc::new(paint::Glyphs::fit(item.rect, item.lines, theme.ink, "")?),
                }));
                continue;
            }
            let text = edit.unwrap_or(&item.machine);
            if let Some(old) = self.blocks.get(position).filter(|r| r.text == text) {
                out.push(old.clone());
                continue;
            }
            out.push(Arc::new(Rendered {
                text: text.into(),
                glyphs: Arc::new(paint::Glyphs::fit(item.rect, item.lines, theme.ink, text)?),
            }));
        }
        Ok(out)
    }

    pub(super) fn theme(&self, position: usize) -> Theme {
        self.theme[position]
    }

    pub(super) unsafe fn draw(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        viewport: crate::viewport::Viewport,
        opacity: f32,
    ) -> Result<()> {
        let origin = [
            viewport.origin.x + self.map.origin[0] * viewport.scale,
            viewport.origin.y + self.map.origin[1] * viewport.scale,
        ];
        paint::transformed(
            target,
            origin,
            self.map.scale.map(|x| x * viewport.scale),
            || {
                for item in &self.blocks {
                    item.glyphs.draw(target, brush, opacity)?;
                }
                Ok(())
            },
        )
    }
}

fn replace(base: &mut [u8], width: usize, rect: PixelRect, patch: &[u8]) {
    let stride = rect.width * 4;
    for (row, pixels) in patch.chunks_exact(stride).enumerate() {
        let offset = ((rect.y + row) * width + rect.x) * 4;
        base[offset..offset + stride].copy_from_slice(pixels);
    }
}
