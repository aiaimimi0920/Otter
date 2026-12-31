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
    sync::{Arc, OnceLock, Weak},
};
use windows::{
    core::{w, Result, HSTRING},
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
    edit: raster::Edit,
    occupied: usize,
}

/// OCR boxes bound the actual ink, not the font's paragraph line box. Keep
/// the source face/weight/size cap stable when the replacement gets shorter.
#[derive(Debug)]
pub(super) struct OcrLine {
    cjk: bool,
    bold: bool,
    em: f32,
    ink_center: f32,
    // One source line can back many drafts and exports. Cache just its
    // source-pixel baseline, never the apartment-local DirectWrite layout.
    baseline: OnceLock<f32>,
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
        let (mut top, mut bottom) = (r.height, 0);
        let dy = (r.height / 32).max(1);
        // Bounded, source-resolution stroke density; ignore antialias fringes.
        if contrast > 0 {
            for y in (r.y..r.bottom()).step_by(dy) {
                for x in (r.x..r.right()).step_by((r.width / 128).max(1)) {
                    let at = (y * image.width as usize + x) * 4;
                    let p = &image.pixels[at..at + 4];
                    let strength = distance([p[2], p[1], p[0]]) * 100;
                    solid += i32::from(p[3] == 255 && strength > contrast * 78);
                    // Include thin ascenders/descenders even when they are not
                    // dense enough to be evidence for a bold face.
                    if p[3] == 255 && strength > contrast * 38 {
                        top = top.min(y - r.y);
                        bottom = (y - r.y + dy).min(r.height);
                    }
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
            // No ink evidence leaves top == height and bottom == 0.
            ink_center: (top + bottom) as f32 * 0.5,
            baseline: OnceLock::new(),
        }
    }

    fn family(&self) -> &'static str {
        if self.cjk {
            "Microsoft YaHei UI"
        } else {
            "Segoe UI"
        }
    }

    fn weight(&self) -> DWRITE_FONT_WEIGHT {
        if self.bold {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        }
    }

    unsafe fn format(&self, factory: &IDWriteFactory, em: f32) -> Result<IDWriteTextFormat> {
        let f = factory.CreateTextFormat(
            &HSTRING::from(self.family()),
            None,
            self.weight(),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            em,
            w!("zh-CN"),
        )?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        Ok(f)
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
        if let Some(row) = source.as_ref() {
            if let Some(style) = &row.style {
                let (fit, occupied, edit) = unsafe { row.fit(style, &text)? };
                let rect = PixelRect {
                    width: row.width,
                    ..occupied
                };
                return Ok(Self {
                    edit,
                    occupied: occupied.width,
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
            edit: source.as_ref().map_or_else(
                || raster::Edit::plain(0..rect.width),
                |row| row.multiline(&text),
            ),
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
            .map(|r| r.preview(&plan.edit, plan.rect.height.max(self.rect.height), cached))
            .transpose()?;
        Ok((layout, preview))
    }

    pub(super) fn needs_ocr_repair(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|row| row.needs_repair(&self.edit))
    }

    pub(super) fn bake_ocr(
        &self,
        base: &mut [u8],
        cached: Option<&otter_core::translation_inpaint::Patch>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        if let Some(row) = &self.source {
            row.bake(base, &self.edit, cached, cancelled)?;
        }
        Ok(())
    }

    pub(super) fn selection_font(
        &self,
        sx: f64,
        sy: f64,
    ) -> Option<otter_core::native_ocr_scene::SelectionFont> {
        let style = self.source.as_ref()?.style.as_ref()?;
        // Raster-only rows haven't been calibrated. Keep their existing OCR projection.
        (!self.text.is_empty()).then(|| otter_core::native_ocr_scene::SelectionFont {
            family: style.family(),
            weight: style.weight().0 as u16,
            em: f64::from(self.fit.em) * sx,
            line_height: self.selection_line_height() as f64 * sy,
            wrap: self.ocr_wrap(),
        })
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

    pub(super) fn spare_height(&self) -> usize {
        self.source
            .as_ref()
            .map_or(0, |r| r.height() - self.rect.height)
    }

    pub(super) fn ocr_overflow(&self) -> bool {
        self.source.is_some() && !self.fit.fully_visible
    }

    fn ocr_wrap(&self) -> bool {
        self.rect.height > self.selection_line_height() || self.ocr_overflow()
    }

    fn selection_line_height(&self) -> usize {
        self.source
            .as_ref()
            .map_or(self.rect.height, |r| r.rect.height)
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
        if let Some(row) = self.source.as_ref() {
            if let Some(style) = &row.style {
                return row
                    .layout(
                        &factory,
                        style,
                        &self.text,
                        self.fit.em,
                        self.rect.height,
                        self.ocr_wrap(),
                    )
                    .map(|(layout, _)| layout);
            }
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
        if self.text.is_empty() || self.edit.ink.is_empty() {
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
                &self.edit.ink,
                self.rect.x,
                self.rect.y,
                self.rect.height,
            )
        });
        let color = brush.GetColor();
        brush.SetColor(&rgba(self.color, opacity));
        let result = self.edit.inks.draw(
            target,
            brush,
            [self.rect.x, self.rect.y],
            self.rect.height,
            || {
                target.DrawTextLayout(
                    D2D_POINT_2F {
                        x: self.rect.x as f32 + self.inset(),
                        y: self.rect.y as f32 + self.inset(),
                    },
                    &layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                Ok(())
            },
        );
        brush.SetColor(&color);
        result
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
