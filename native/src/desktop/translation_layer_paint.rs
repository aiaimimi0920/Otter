//! Fit immutable, source-resolution block geometry once; shape the same text on the owning D2D thread at any output density.
use super::{annotation_text, render_frame};
#[path = "translation_ocr_pixels.rs"]
pub(super) mod raster;
use otter_core::{
    translation_block_layout::{self as shape, Alignment, PixelRect},
    translation_color_fit::Rgb,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, Weak},
};
use windows::{
    core::{w, Result},
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
};

#[derive(Debug)]
pub(super) struct Glyphs {
    text: Vec<u16>,
    fit: shape::Fit,
    rect: PixelRect,
    color: Rgb,
    pub(super) source: Option<Arc<raster::Source>>,
    band: std::ops::Range<usize>,
    occupied: usize,
}

/// OCR boxes bound the actual ink, not the font's paragraph line box. Keep
/// the source face/weight/size cap stable when the replacement gets shorter.
#[derive(Clone, Copy, Debug)]
pub(super) struct OcrLine {
    cjk: bool,
    bold: bool,
    em: f32,
}

impl OcrLine {
    pub(super) fn sample(
        image: &super::image::Image,
        r: PixelRect,
        text: &str,
        paper: Rgb,
        ink: Rgb,
    ) -> Self {
        let cjk = text
            .chars()
            .any(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'));
        let distance = |rgb: Rgb| -> u32 {
            rgb.into_iter()
                .zip(paper)
                .map(|(a, b)| u32::from(a.abs_diff(b)))
                .sum()
        };
        let contrast = distance(ink);
        let (mut solid, mut count) = (0, 0);
        // Bounded, source-resolution stroke density; ignore antialias fringes.
        if cjk && contrast > 0 {
            for y in (r.y..r.bottom()).step_by((r.height / 32).max(1)) {
                for x in (r.x..r.right()).step_by((r.width / 128).max(1)) {
                    let at = (y * image.width as usize + x) * 4;
                    let p = &image.pixels[at..at + 4];
                    solid += i32::from(
                        p[3] == 255 && distance([p[2], p[1], p[0]]) * 100 > contrast * 78,
                    );
                    count += 1;
                }
            }
        }
        let mut em = r.height as f32 * if cjk { 1.06 } else { 1.23 };
        if cjk {
            let cells = text
                .chars()
                .map(|ch| if ch.is_ascii() { 0.55 } else { 1. })
                .sum::<f32>();
            em = em.min(r.width as f32 / cells);
        }
        Self {
            cjk,
            bold: solid * 10 > count * 3,
            em: em.clamp(1., 256.),
        }
    }

    unsafe fn format(self, factory: &IDWriteFactory, em: f32) -> Result<IDWriteTextFormat> {
        let f = factory.CreateTextFormat(
            if self.cjk {
                w!("Microsoft YaHei UI")
            } else {
                w!("Segoe UI")
            },
            None,
            if self.bold {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            em,
            w!(""),
        )?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(f)
    }

    unsafe fn fit(
        self,
        rect: PixelRect,
        text: &[u16],
        row: &raster::Source,
    ) -> Result<(shape::Fit, usize, std::ops::Range<usize>)> {
        let mut em = self.em;
        let mut occupied = 0;
        let mut aligned = false;
        let mut fully_visible = true;
        if !text.is_empty() {
            let factory = annotation_text::shared_factory()?;
            let format = self.format(&factory, em)?;
            let layout =
                factory.CreateTextLayout(text, &format, rect.width as f32, rect.height as f32)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let width = m.widthIncludingTrailingWhitespace;
            if let Some(scale) = row.prefix_scale(text, &layout, width)? {
                em *= scale;
                aligned = true;
            } else if width > rect.width as f32 {
                let fitted = em * rect.width as f32 / width;
                em = fitted.max(em.min(12.));
                fully_visible = em <= fitted;
            }
            occupied = ((width * em / self.em).ceil() as usize).min(rect.width);
        }
        let band = if aligned {
            row.aligned_band(text)
        } else {
            row.band(text, em)
        };
        Ok((
            shape::Fit {
                em,
                alignment: Alignment::Paragraph,
                fully_visible,
            },
            occupied,
            band,
        ))
    }
}
type Layouts = VecDeque<(Weak<Glyphs>, IDWriteTextLayout)>;
thread_local! {
    static LAYOUTS: RefCell<Layouts> = const { RefCell::new(VecDeque::new()) };
}

pub(super) unsafe fn format(factory: &IDWriteFactory, em: f32) -> Result<IDWriteTextFormat> {
    let f = factory.CreateTextFormat(
        w!("Segoe UI"),
        None,
        DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        em,
        w!(""),
    )?;
    f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
    Ok(f)
}

fn extent(rect: PixelRect) -> (f32, f32) {
    let [width, height] = shape::text_extent(rect);
    (width, height)
}

impl Glyphs {
    pub(super) fn fit(
        rect: PixelRect,
        lines: usize,
        color: Rgb,
        text: &str,
        source: Option<Arc<raster::Source>>,
    ) -> Result<Self> {
        Self::fit_units(rect, lines, color, text.encode_utf16().collect(), source)
    }

    fn fit_units(
        rect: PixelRect,
        lines: usize,
        color: Rgb,
        text: Vec<u16>,
        source: Option<Arc<raster::Source>>,
    ) -> Result<Self> {
        if let Some(row) = source.as_ref().filter(|_| !text.contains(&10)) {
            if let Some(style) = row.style {
                let rect = PixelRect {
                    width: row.width,
                    ..rect
                };
                let (fit, width, band) = unsafe { style.fit(rect, &text, row)? };
                return Ok(Self {
                    band,
                    occupied: width.max(row.rect.width),
                    text,
                    fit,
                    rect,
                    color,
                    source,
                });
            }
        }
        let factory = unsafe { annotation_text::shared_factory()? };
        let failure = std::cell::Cell::new(None);
        let fit = shape::fit(rect, lines, |em, w| {
            let result = unsafe {
                (|| {
                    let f = format(&factory, em)?;
                    let layout = factory.CreateTextLayout(&text, &f, w, 65536.0)?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut m)?;
                    Ok::<_, windows::core::Error>(shape::Metrics {
                        width: m.widthIncludingTrailingWhitespace,
                        height: m.height,
                        lines: m.lineCount,
                    })
                })()
            };
            result.unwrap_or_else(|error| {
                failure.set(Some(error));
                shape::Metrics {
                    width: f32::INFINITY,
                    height: f32::INFINITY,
                    lines: 1,
                }
            })
        });
        if let Some(error) = failure.into_inner() {
            return Err(error);
        }
        Ok(Self {
            band: source
                .as_ref()
                .map_or(0..rect.width, |row| row.band(&text, fit.em)),
            occupied: rect.width,
            text,
            fit,
            rect,
            color,
            source,
        })
    }

    #[cfg(test)]
    pub(super) fn draft(
        &self,
        lines: usize,
        units: Vec<u16>,
    ) -> Result<crate::surface_text::Layout> {
        Ok(self.draft_frame(lines, units, &Default::default())?.0)
    }

    pub(super) fn draft_frame(
        &self,
        lines: usize,
        units: Vec<u16>,
        cached: &raster::repair::Repair,
    ) -> Result<(crate::surface_text::Layout, Option<raster::Preview>)> {
        let updated;
        let plan = if self.text == units {
            self
        } else {
            let rect = self.source.as_ref().map_or(self.rect, |r| r.rect);
            updated = Self::fit_units(rect, lines, self.color, units.clone(), self.source.clone())?;
            &updated
        };
        let layout =
            crate::surface_text::Layout::from_annotation(unsafe { plan.layout()? }, units)?;
        let preview = plan
            .source
            .as_ref()
            .map(|r| r.preview(plan.band.clone(), cached))
            .transpose()?;
        Ok((layout, preview))
    }

    pub(super) fn needs_ocr_repair(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|row| row.needs_repair(&self.band))
    }

    pub(super) fn bake_ocr(
        &self,
        base: &mut [u8],
        cached: Option<&otter_core::translation_inpaint::Patch>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        if let Some(row) = &self.source {
            row.bake(base, &self.band, cached, cancelled)?;
        }
        Ok(())
    }

    pub(super) fn occupied_rect(&self) -> PixelRect {
        PixelRect {
            width: self.occupied,
            ..self.rect
        }
    }

    pub(super) fn spare_width(&self) -> usize {
        self.source.as_ref().map_or(0, |r| r.width - self.occupied)
    }

    pub(super) fn centered(&self) -> bool {
        self.fit.alignment == Alignment::Center
    }

    pub(super) fn inset(&self) -> f32 {
        if self.source.is_some() {
            0.
        } else {
            1.
        }
    }

    unsafe fn layout(&self) -> Result<IDWriteTextLayout> {
        let factory = annotation_text::shared_factory()?;
        if let Some(style) = self
            .source
            .as_ref()
            .and_then(|r| r.style)
            .filter(|_| !self.text.contains(&10))
        {
            let f = style.format(&factory, self.fit.em)?;
            return factory.CreateTextLayout(
                &self.text,
                &f,
                self.rect.width as f32,
                self.rect.height as f32,
            );
        }
        let f = format(&factory, self.fit.em)?;
        if self.centered() {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        }
        let (w, h) = extent(self.rect);
        factory.CreateTextLayout(&self.text, &f, w, h)
    }

    pub(super) unsafe fn draw(
        self: &Arc<Self>,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        opacity: f32,
    ) -> Result<()> {
        if self.text.is_empty() || self.band.is_empty() {
            return Ok(());
        }
        // Keep COM objects apartment-local; immutable glyph plans can be frozen across workers.
        let layout = LAYOUTS.with(|layouts| {
            let mut layouts = layouts.borrow_mut();
            layouts.retain(|(key, _)| key.strong_count() > 0);
            let key = Arc::downgrade(self);
            if let Some((_, layout)) = layouts.iter().find(|(k, _)| k.ptr_eq(&key)) {
                return Ok::<_, windows::core::Error>(layout.clone());
            }
            let layout = self.layout()?;
            if layouts.len() == shape::MAX_BLOCKS * 2 {
                layouts.pop_front();
            }
            layouts.push_back((key, layout.clone()));
            Ok(layout)
        })?;
        let _clip = self.source.as_ref().map(|_| {
            raster::clip(
                target,
                &self.band,
                self.rect.x,
                self.rect.y,
                self.rect.height,
            )
        });
        let color = brush.GetColor();
        brush.SetColor(&rgba(self.color, opacity));
        target.DrawTextLayout(
            D2D_POINT_2F {
                x: self.rect.x as f32 + self.inset(),
                y: self.rect.y as f32 + self.inset(),
            },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        brush.SetColor(&color);
        Ok(())
    }
}

pub(super) fn rgba([r, g, b]: Rgb, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    }
}

/// Compose the current world-to-target transform with a source-pixel projection.
pub(super) unsafe fn transformed(
    target: &ID2D1RenderTarget,
    origin: [f32; 2],
    scale: [f32; 2],
    draw: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let _restore = render_frame::save_transform(target);
    let mut m = Default::default();
    target.GetTransform(&mut m);
    m.M31 += origin[0] * m.M11 + origin[1] * m.M21;
    m.M32 += origin[0] * m.M12 + origin[1] * m.M22;
    m.M11 *= scale[0];
    m.M12 *= scale[0];
    m.M21 *= scale[1];
    m.M22 *= scale[1];
    target.SetTransform(&m);
    draw()
}
