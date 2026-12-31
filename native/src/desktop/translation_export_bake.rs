//! Freeze only thread-safe backdrop/glyph data. Export never consumes the HUD or an EDIT control.
use super::{
    image::Image,
    translation_blocks::{Block, Blocks},
    translation_layer_paint as paint,
    translation_overrides::{Mode, TranslationOverrides},
};
use crate::{crop_geometry::Rect, image_projection::Projection, pixels};
use otter_core::{
    translation_block_layout::PixelRect,
    translation_color_fit::Rgb,
    translation_inpaint::{inpaint_block_cancellable, Patch},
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
    repaired: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Theme {
    pub(super) paper: Rgb,
    pub(super) ink: Rgb,
}

impl Rendered {
    fn new(
        item: &Block,
        ink: Rgb,
        edit: Option<&str>,
        source: Option<Arc<paint::raster::Source>>,
    ) -> Result<Arc<Self>> {
        let text = edit.unwrap_or(&item.machine);
        // Unedited OCR has no glyph pass; the image is the authoritative render.
        let painted = if source.is_some() && edit.is_none() {
            ""
        } else {
            text
        };
        let glyphs = Arc::new(paint::Glyphs::fit(
            item.rect, item.lines, ink, painted, source,
        )?);
        Ok(Arc::new(Self {
            text: text.into(),
            repaired: edit.is_some() && glyphs.needs_ocr_repair(),
            glyphs,
        }))
    }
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
        // Untouched OCR lines and appended suffixes only need a glyph pass.
        // Keep the original lease until the first repair actually writes pixels.
        let mut base = image.clone();
        let mut theme = Vec::with_capacity(blocks.items.len());
        let mut rendered = Vec::with_capacity(blocks.items.len());
        let frost = overrides.is_some_and(|o| o.mode() == Mode::FrostedOverlay);
        for item in &blocks.items {
            check()?;
            let edit = overrides.and_then(|o| o.edit(item.index));
            if blocks.ocr_only {
                // Always measure the untouched source. Inpainting estimates a
                // translation palette, not the color of this OCR line.
                let r = item.rect;
                let (paper, ink) = otter_core::native_ocr_scene::sample_rect_colors(
                    image.width,
                    image.height,
                    &image.pixels,
                    [r.x, r.y, r.width, r.height].map(|v| v as f64),
                );
                let source = paint::raster::Source::new(image, blocks, item, paper, ink, frost);
                let row = Rendered::new(item, ink, edit, Some(Arc::new(source)))?;
                if row.repaired {
                    row.glyphs
                        .bake_ocr(writable(&mut base.pixels)?, None, &cancelled)?;
                }
                theme.push(Theme { paper, ink });
                rendered.push(row);
                continue;
            }
            let patch = inpaint_block_cancellable(
                &image.pixels,
                (image.width, image.height),
                item.rect,
                frost,
                &cancelled,
            )
            .map_err(paint::raster::repair::failure)?;
            replace(writable(&mut base.pixels)?, image, item.rect, &patch);
            theme.push(Theme {
                paper: patch.background,
                ink: patch.ink,
            });
            rendered.push(Rendered::new(item, patch.ink, edit, None)?);
        }
        check()?;
        Ok(Self {
            base,
            theme: Arc::new(theme),
            blocks: rendered,
            map,
            identity: Arc::new(()),
        })
    }

    // An inline commit changes exactly one row of the same immutable generation.
    // Reuse other rows and restore the old band before applying a narrower edit.
    pub(super) fn edit_ocr(
        &self,
        image: &Image,
        blocks: &Blocks,
        overrides: Option<&TranslationOverrides>,
        index: usize,
        patch: Option<&Patch>,
    ) -> Result<Self> {
        let pos = blocks
            .items
            .iter()
            .position(|b| b.index == index)
            .ok_or(windows::Win32::Foundation::E_INVALIDARG)?;
        let item = &blocks.items[pos];
        let old = &self.blocks[pos];
        let edit = overrides.and_then(|o| o.edit(index));
        let row = Rendered::new(item, self.theme[pos].ink, edit, old.glyphs.source.clone())?;
        let r = item.rect;
        let mut base = self.base.clone();
        if old.repaired || row.repaired {
            // Overlapping OCR boxes must still composite in original layer order.
            let mut other_repairs = false;
            for (i, b) in blocks.items.iter().enumerate() {
                if i == pos || !self.blocks[i].repaired {
                    continue;
                }
                other_repairs = true;
                if b.rect.x < r.right()
                    && r.x < b.rect.right()
                    && b.rect.y < r.bottom()
                    && r.y < b.rect.bottom()
                {
                    return Self::prepare(image, blocks, self.map, overrides);
                }
            }
            if !other_repairs {
                base = image.clone();
            } else if old.repaired {
                let bytes = writable(&mut base.pixels)?;
                // A shifted suffix can occupy the verified blank margin. Put
                // those pixels back before a shorter edit or a row reset.
                let width = old.glyphs.occupied_rect().width;
                for y in r.y..r.bottom() {
                    let start = (y * image.width as usize + r.x) * 4;
                    let span = start..start + width * 4;
                    bytes[span.clone()].copy_from_slice(&image.pixels[span]);
                }
            }
            if row.repaired {
                row.glyphs
                    .bake_ocr(writable(&mut base.pixels)?, patch, &|| false)?;
            }
        }
        let mut rendered = self.blocks.clone();
        rendered[pos] = row;
        Ok(Self {
            base,
            theme: self.theme.clone(),
            blocks: rendered,
            map: self.map,
            identity: Arc::new(()),
        })
    }

    pub(super) fn restyle(
        &self,
        blocks: &Blocks,
        overrides: Option<&TranslationOverrides>,
    ) -> Result<Self> {
        debug_assert!(!blocks.ocr_only);
        let mut out = Vec::with_capacity(blocks.items.len().min(self.theme.len()));
        for (position, (item, theme)) in blocks.items.iter().zip(self.theme.iter()).enumerate() {
            let edit = overrides.and_then(|o| o.edit(item.index));
            let text = edit.unwrap_or(&item.machine);
            if let Some(old) = self.blocks.get(position).filter(|r| r.text == text) {
                out.push(old.clone());
                continue;
            }
            out.push(Rendered::new(item, theme.ink, edit, None)?);
        }
        Ok(Self {
            base: self.base.clone(),
            theme: self.theme.clone(),
            map: self.map,
            blocks: out,
            identity: Arc::new(()),
        })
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

fn writable(base: &mut pixels::Pixels) -> Result<&mut [u8]> {
    if base.as_mut_unique().is_none() {
        let lease = pixels::reserve(base.len()).ok_or(E_OUTOFMEMORY)?;
        *base = pixels::Pixels::from_reserved(base.to_vec(), lease);
    }
    base.as_mut_unique().ok_or_else(|| E_OUTOFMEMORY.into())
}

fn replace(
    base: &mut [u8],
    image: &Image,
    block: PixelRect,
    patch: &otter_core::translation_inpaint::Patch,
) {
    let rect = patch.rect;
    let stride = rect.width * 4;
    for (row, pixels) in patch.pixels.chunks_exact(stride).enumerate() {
        let y = rect.y + row;
        let offset = (y * image.width as usize + rect.x) * 4;
        let dst = &mut base[offset..offset + stride];
        // Neighboring patches are sampled from the immutable original. Their
        // padding may feather untouched paper, but must never undo a repair.
        let padding = |dst: &mut [u8], range: std::ops::Range<usize>| {
            for i in range.step_by(4) {
                if dst[i..i + 4] == image.pixels[offset + i..offset + i + 4] {
                    dst[i..i + 4].copy_from_slice(&pixels[i..i + 4]);
                }
            }
        };
        if (block.y..block.bottom()).contains(&y) {
            let start = (block.x - rect.x) * 4;
            let end = start + block.width * 4;
            dst[start..end].copy_from_slice(&pixels[start..end]);
            padding(dst, 0..start);
            padding(dst, end..stride);
        } else {
            padding(dst, 0..stride);
        }
    }
}
