//! OCR is a text index over a raster, not permission to typeset the screenshot again.
//! The same source-pixel interval controls backdrop repair and glyph clipping.
use super::{render_frame::Clip, OcrLine, PixelRect, Rgb};
use crate::{
    desktop::{
        image::Image,
        translation_blocks::{Block, Blocks},
    },
    pixels::{self, Pixels},
};
use otter_core::translation_inpaint::{inpaint_block_cancellable, Patch};
use std::ops::Range;
#[path = "translation_ocr_repair.rs"]
pub(in crate::desktop) mod repair;
use windows::{
    core::Result,
    Win32::{
        Foundation::E_OUTOFMEMORY,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::IDWriteTextLayout,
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
        let rect = item.rect;
        let style =
            (item.lines == 1).then(|| OcrLine::sample(image, rect, &item.machine, paper, ink));
        let mut width = rect.width;
        // Only borrow a bounded, contiguous strip of paper. Neither another
        // OCR block nor an unrecognised divider may be covered by an append.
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
                .min(rect.right() + (6 * rect.height).min(256));
            for x in rect.right()..limit {
                // An OCR edge can bisect one column of subpixel antialiasing.
                let tolerance = if x == rect.right() { 76 } else { 6 };
                if (rect.y..rect.bottom()).any(|y| {
                    let i = (y * image.width as usize + x) * 4;
                    let p = &image.pixels[i..i + 4];
                    p[3] != 255
                        || [p[2], p[1], p[0]]
                            .into_iter()
                            .zip(paper)
                            .any(|(a, b)| a.abs_diff(b) > tolerance)
                }) {
                    break;
                }
                width += 1;
            }
        }
        Self {
            pixels: image.pixels.clone(),
            size: (image.width, image.height),
            original: item.machine.encode_utf16().collect(),
            rect,
            style,
            width,
            frost,
            paper,
        }
    }

    // For an intact Latin/mixed prefix, measure its actual advance rather than
    // assuming every letter or digit has the same width. Reject bidi or a join
    // inside a cluster; the edit then uses the ordinary whole-row fit.
    pub(super) unsafe fn prefix_scale(
        &self,
        units: &[u16],
        layout: &IDWriteTextLayout,
        width: f32,
    ) -> Result<Option<f32>> {
        let n = self.original.len();
        if n == 0
            || !units.starts_with(&self.original)
            || !units.iter().all(
                |c| matches!(*c, 0x20..=0x7e | 0x3000..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff60),
            )
        {
            return Ok(None);
        }
        let mut advance = width;
        if n < units.len() {
            let mut hit = Default::default();
            let mut top = 0.;
            layout.HitTestTextPosition(n as u32, false, &mut advance, &mut top, &mut hit)?;
            if hit.textPosition != n as u32 || hit.bidiLevel != 0 {
                return Ok(None);
            }
        }
        let scale = self.rect.width as f32 / advance;
        Ok(
            ((0.8..=1.2).contains(&scale) && width * scale <= self.width as f32 + 0.01)
                .then_some(scale),
        )
    }

    pub(super) fn aligned_band(&self, units: &[u16]) -> Range<usize> {
        if units == self.original {
            0..0
        } else {
            self.rect.width..self.width
        }
    }

    pub(super) fn band(&self, units: &[u16], em: f32) -> Range<usize> {
        let old = &self.original;
        if old == units {
            return 0..0;
        }
        let full = 0..self.width;
        let Some(style) = self.style else {
            return full;
        };
        if units.contains(&10) || (em - style.em).abs() > 0.01 {
            return full;
        }
        // Only split on a predictable full-width character grid. Never cut
        // through a variable-width cluster, a surrogate pair or a ligature.
        let han = |c: &u16| matches!(*c, 0x3400..=0x9fff | 0xf900..=0xfaff);
        if !old.iter().all(han) || (em * old.len() as f32 - self.rect.width as f32).abs() > 1. {
            return full;
        }
        let prefix = old.iter().zip(units).take_while(|(a, b)| a == b).count();
        let suffix = if units.len() == old.len() && units.iter().all(han) {
            old.iter()
                .rev()
                .zip(units.iter().rev())
                .take_while(|(a, b)| a == b)
                .count()
        } else {
            0
        };
        let edge = |n: usize| ((n as f32 * em).round() as usize).min(self.rect.width);
        let end = if suffix == 0 {
            self.width
        } else {
            edge(old.len() - suffix)
        };
        edge(prefix)..end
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

    pub(super) fn needs_repair(&self, band: &Range<usize>) -> bool {
        !band.is_empty() && band.start < self.rect.width
    }

    pub(super) fn bake(
        &self,
        base: &mut [u8],
        band: &Range<usize>,
        cached: Option<&Patch>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        if self.needs_repair(band) {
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
            self.repair(&mut base[at..], stride, band, patch);
        }
        Ok(())
    }

    // Keep one cleaned patch per live EDIT, not per key stroke or frozen export.
    pub(super) fn preview(&self, band: Range<usize>, cached: &repair::Repair) -> Result<Preview> {
        let r = self.rect;
        let stride = self.width * 4;
        let n = stride * r.height;
        let lease = pixels::reserve(n).ok_or(E_OUTOFMEMORY)?;
        let mut bytes = Vec::with_capacity(n);
        for y in r.y..r.bottom() {
            let at = (y * self.size.0 as usize + r.x) * 4;
            bytes.extend_from_slice(&self.pixels[at..at + stride]);
        }
        if self.needs_repair(&band) {
            if let Some(patch) = cached.request(self)? {
                self.repair(&mut bytes, self.width, &band, patch);
            } else {
                // Temporary paper hides the original glyphs in the draft only.
                // Preserve premultiplied alpha, prefix, suffix and append space.
                let [r8, g8, b8] = self.paper;
                for row in bytes.chunks_exact_mut(stride) {
                    for p in row[band.start * 4..band.end.min(r.width) * 4].chunks_exact_mut(4) {
                        let a = u16::from(p[3]);
                        p[..3].copy_from_slice(
                            &[b8, g8, r8].map(|v| ((u16::from(v) * a + 127) / 255) as u8),
                        );
                    }
                }
            }
        }
        Ok(Preview {
            pixels: Pixels::from_reserved(bytes, lease),
            width: self.width,
            height: r.height,
            band,
        })
    }
}

pub(in crate::desktop) struct Preview {
    pixels: Pixels,
    width: usize,
    height: usize,
    band: Range<usize>,
}

impl Preview {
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
            layout.draw_color_fonts(t, brush)?;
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
