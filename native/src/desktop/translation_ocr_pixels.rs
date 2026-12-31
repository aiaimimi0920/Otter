//! OCR is a text index over a raster, not permission to typeset the screenshot again.
//! Draft and committed output share a single source-pixel edit plan.
use super::{render_frame::Clip, OcrLine, PixelRect, Rgb};
use crate::{
    desktop::{
        image::Image,
        translation_blocks::{Block, Blocks},
    },
    pixels::{self, Pixels},
};
use otter_core::translation_inpaint::{inpaint_block_cancellable, Patch};
use std::{ops::Range, sync::OnceLock};
#[path = "translation_ocr_ink.rs"]
mod ink;
use ink::Inks;
#[path = "translation_ocr_layout.rs"]
mod layout;
pub(super) use layout::Edit;
#[path = "translation_ocr_repair.rs"]
pub(in crate::desktop) mod repair;
use windows::{
    core::Result,
    Win32::{
        Foundation::E_OUTOFMEMORY,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
    },
};

#[derive(Debug)]
pub(in crate::desktop) struct Source {
    pixels: Pixels,
    size: (u32, u32),
    original: Vec<u16>,
    pub(super) rect: PixelRect,
    pub(super) style: Option<OcrLine>,
    pub(super) width: usize,
    bottom: usize,
    clearance: OnceLock<usize>,
    frost: bool,
    paper: Rgb,
}

impl Source {
    pub(in crate::desktop) fn new(
        image: &Image,
        blocks: &Blocks,
        item: &Block,
        paper: Rgb,
        ink: Rgb,
        frost: bool,
    ) -> Self {
        let mut rect = item.rect;
        let style =
            (item.lines == 1).then(|| OcrLine::sample(image, rect, &item.machine, paper, ink));
        let mut width = rect.width;
        // Keep the scan bounded by pixel work, not by the number of letters
        // inserted. A flat, wide input field can offer much more than six em.
        if style.is_some() && rect.height <= 256 {
            let limit = blocks
                .items
                .iter()
                .filter(|b| {
                    // Rounding two touching fractional boxes may overlap a column.
                    b.rect.right() > rect.right()
                        && b.rect.y < rect.bottom()
                        && b.rect.bottom() > rect.y
                })
                .map(|b| b.rect.x)
                .min()
                .unwrap_or(image.width as usize)
                .min(rect.right() + 1_048_576 / rect.height);
            let mut include_fringe = false;
            for x in rect.right()..limit {
                // WinRT's tight right edge can bisect the final slash. A few
                // attached edge pixels are not a divider or an adjacent icon.
                let mut fringe = 0;
                if (rect.y..rect.bottom()).any(|y| {
                    let i = (y * image.width as usize + x) * 4;
                    let p = &image.pixels[i..i + 4];
                    if adjacent_paper(p, &image.pixels[i - 4..i], paper) {
                        return false;
                    }
                    fringe += 1;
                    p[3] != 255
                        || x != rect.right()
                        || fringe > rect.height / 2
                        || is_paper(&image.pixels[i - 4..i], paper)
                }) {
                    break;
                }
                include_fringe |= fringe > 0;
                width += 1;
            }
            // Move and erase the fringe along with the source suffix. Leaving
            // it behind would produce a colored dot after a middle insertion.
            rect.width += usize::from(include_fringe);
        }
        let bottom = blocks
            .items
            .iter()
            .filter(|b| {
                b.rect.bottom() > rect.bottom()
                    && b.rect.x < rect.x + width
                    && b.rect.right() > rect.x
            })
            .map(|b| b.rect.y)
            .min()
            .unwrap_or(image.height as usize);
        Self {
            pixels: image.pixels.clone(),
            size: (image.width, image.height),
            original: item.machine.encode_utf16().collect(),
            rect,
            style,
            width,
            bottom,
            clearance: OnceLock::new(),
            frost,
            paper,
        }
    }

    // Never touch the paper below unrelated rows while opening a pin. Scan
    // it once on demand and reuse that limit through drafts and undo/redo.
    pub(super) fn height(&self) -> usize {
        let r = self.rect;
        if self.style.is_none() {
            return r.height;
        }
        *self.clearance.get_or_init(|| {
            let bottom = self.bottom.min(r.bottom() + 2_097_152 / self.width);
            let available = (r.bottom()..bottom)
                .take_while(|&y| {
                    let i = (y * self.size.0 as usize + r.x) * 4;
                    let prev = i - self.size.0 as usize * 4;
                    self.pixels[i..i + self.width * 4]
                        .chunks_exact(4)
                        .zip(self.pixels[prev..prev + self.width * 4].chunks_exact(4))
                        .all(|(p, above)| adjacent_paper(p, above, self.paper))
                })
                .count();
            r.height + available / r.height * r.height
        })
    }

    pub(super) fn multiline(&self, text: &[u16]) -> Edit {
        Edit::plain(if self.original == text {
            0..0
        } else {
            0..self.width
        })
    }

    fn patch(&self, cancelled: &dyn Fn() -> bool) -> Result<Patch> {
        inpaint_block_cancellable(&self.pixels, self.size, self.rect, self.frost, cancelled)
            .map_err(repair::failure)
    }

    fn repair(&self, bytes: &mut [u8], stride: usize, band: &Range<usize>, patch: &Patch) {
        let r = self.rect;
        let n = (band.end.min(r.width) - band.start) * 4;
        for y in 0..r.height {
            let to = (y * stride + band.start) * 4;
            let from =
                ((r.y - patch.rect.y + y) * patch.rect.width + r.x - patch.rect.x + band.start) * 4;
            bytes[to..to + n].copy_from_slice(&patch.pixels[from..from + n]);
        }
    }

    fn place_original(&self, bytes: &mut [u8], stride: usize, edit: &Edit) {
        let r = self.rect;
        for (span, to) in &edit.moves {
            let n = span.len() * 4;
            for y in 0..r.height {
                let src = ((r.y + y) * self.size.0 as usize + r.x + span.start) * 4;
                let dst = (y * stride + to) * 4;
                bytes[dst..dst + n].copy_from_slice(&self.pixels[src..src + n]);
            }
        }
    }

    pub(super) fn needs_repair(&self, edit: &Edit) -> bool {
        !edit.erase(self.rect.width).is_empty()
    }

    pub(super) fn bake(
        &self,
        base: &mut [u8],
        edit: &Edit,
        cached: Option<&Patch>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        let band = edit.erase(self.rect.width);
        if !band.is_empty() {
            let stride = self.size.0 as usize;
            let at = (self.rect.y * stride + self.rect.x) * 4;
            let computed;
            let patch = match cached {
                Some(patch) => patch,
                None => {
                    computed = self.patch(cancelled)?;
                    &computed
                }
            };
            self.repair(&mut base[at..], stride, &band, patch);
            self.place_original(&mut base[at..], stride, edit);
        }
        Ok(())
    }

    // Keep one cleaned patch per live EDIT, not per key stroke or frozen export.
    pub(super) fn preview(
        &self,
        edit: &Edit,
        height: usize,
        cached: &repair::Repair,
    ) -> Result<Preview> {
        let r = self.rect;
        let stride = self.width * 4;
        let n = stride * height;
        let lease = pixels::reserve(n).ok_or(E_OUTOFMEMORY)?;
        let mut bytes = Vec::with_capacity(n);
        for y in r.y..r.y + height {
            let at = (y * self.size.0 as usize + r.x) * 4;
            bytes.extend_from_slice(&self.pixels[at..at + stride]);
        }
        let band = edit.erase(r.width);
        if !band.is_empty() {
            if let Some(patch) = cached.request(self)? {
                self.repair(&mut bytes, self.width, &band, patch);
            } else {
                // Temporary paper hides the original glyphs in the draft only.
                // Preserve premultiplied alpha, prefix, suffix and append space.
                let [r8, g8, b8] = self.paper;
                for row in bytes.chunks_exact_mut(stride).take(r.height) {
                    for p in row[band.start * 4..band.end.min(r.width) * 4].chunks_exact_mut(4) {
                        let a = u16::from(p[3]);
                        p[..3].copy_from_slice(
                            &[b8, g8, r8].map(|v| ((u16::from(v) * a + 127) / 255) as u8),
                        );
                    }
                }
            }
        }
        self.place_original(&mut bytes, self.width, edit);
        Ok(Preview {
            pixels: Pixels::from_reserved(bytes, lease),
            width: self.width,
            height,
            band: edit.ink.clone(),
            inks: edit.inks.clone(),
        })
    }
}

fn is_paper(p: &[u8], paper: Rgb) -> bool {
    p[3] == 255
        && [p[2], p[1], p[0]]
            .into_iter()
            .zip(paper)
            .all(|(a, b)| a.abs_diff(b) <= 6)
}

// The sampled background is centered on the source, not on its right edge.
// Allow gradual drift but stop at a sharp edge or a different color region.
fn adjacent_paper(p: &[u8], prev: &[u8], paper: Rgb) -> bool {
    is_paper(p, paper)
        || (p[3] == 255
            && prev[3] == 255
            && p[..3].iter().zip(prev).all(|(&a, &b)| a.abs_diff(b) <= 2)
            && [p[2], p[1], p[0]]
                .into_iter()
                .zip(paper)
                .all(|(a, b)| a.abs_diff(b) <= 24))
}

pub(in crate::desktop) struct Preview {
    pixels: Pixels,
    width: usize,
    height: usize,
    band: Range<usize>,
    inks: Inks,
}

impl Preview {
    pub(in crate::desktop) fn size(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    pub(in crate::desktop) unsafe fn draw(
        &self,
        t: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        layout: &crate::surface_text::Layout,
    ) -> Result<()> {
        let _lease = pixels::reserve(self.pixels.len()).ok_or(E_OUTOFMEMORY)?;
        let bitmap = t.CreateBitmap(
            D2D_SIZE_U {
                width: self.width as u32,
                height: self.height as u32,
            },
            Some(self.pixels.as_ptr().cast()),
            self.width as u32 * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )?;
        t.DrawBitmap(
            &bitmap,
            None,
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        if !self.band.is_empty() {
            let _clip = clip(t, &self.band, 0, 0, self.height);
            self.inks.draw(t, brush, [0, 0], self.height, || {
                layout.draw_color_fonts(t, brush)
            })?;
        }
        Ok(())
    }
}

pub(super) fn clip<'a>(
    target: &'a ID2D1RenderTarget,
    band: &Range<usize>,
    x: usize,
    y: usize,
    height: usize,
) -> Clip<'a> {
    Clip::push(
        target,
        &D2D_RECT_F {
            left: (x + band.start) as f32,
            top: y as f32,
            right: (x + band.end) as f32,
            bottom: (y + height) as f32,
        },
    )
}
