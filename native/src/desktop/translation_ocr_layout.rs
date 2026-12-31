//! Calibrate a single-line edit against the original OCR run, never against
//! the replacement. Only unambiguous cluster boundaries may split the raster.
use super::{Inks, OcrLine, PixelRect, Source};
use otter_core::translation_block_layout::{Alignment, Fit};
use std::ops::Range;
use windows::{core::Result, Win32::Graphics::DirectWrite::*};

#[path = "translation_ocr_insert.rs"]
mod insert;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "translation_ocr_wrap_tests.rs"]
mod tests;

#[derive(Debug)]
pub(in crate::desktop::translation_layer_paint) struct Edit {
    pub(in crate::desktop::translation_layer_paint) ink: Range<usize>,
    pub(in crate::desktop::translation_layer_paint) inks: Inks,
    // Source bands and their new left edges. Always read from the immutable
    // screenshot: a second insertion must not resample the first one.
    pub(super) moves: Vec<(Range<usize>, usize)>,
}

impl Edit {
    pub(in crate::desktop::translation_layer_paint) fn plain(ink: Range<usize>) -> Self {
        Self {
            ink,
            inks: Inks::default(),
            moves: Vec::new(),
        }
    }

    pub(super) fn erase(&self, width: usize) -> Range<usize> {
        let end = if !self.moves.is_empty() {
            width
        } else {
            self.ink.end.min(width)
        };
        self.ink.start..end
    }
}

struct Line {
    layout: IDWriteTextLayout,
    len: usize,
    width: f32,
    lines: u32,
}

impl Line {
    // DirectWrite reports signed overhangs relative to the layout rectangle.
    // Match the centre of the original glyph outlines to the raster, not the
    // centre of the font's line box (which contains asymmetric leading).
    unsafe fn anchor(&self, style: &OcrLine, step: f32, scale: f32) -> Result<()> {
        if style.baseline.get().is_some() || self.lines != 1 {
            return Ok(());
        }
        let mut line = DWRITE_LINE_METRICS::default();
        let mut count = 0;
        self.layout
            .GetLineMetrics(Some(std::slice::from_mut(&mut line)), &mut count)?;
        let overhang = self.layout.GetOverhangMetrics()?;
        let top = -overhang.top;
        let bottom = step + overhang.bottom;
        if bottom > top {
            let offset = line.baseline - (top + bottom) * 0.5;
            let baseline = (style.ink_center + offset * scale).round().clamp(0., step);
            let _ = style.baseline.set(baseline);
        }
        Ok(())
    }

    unsafe fn edge(&self, at: usize) -> Result<Option<f32>> {
        if at == 0 {
            return Ok(Some(0.));
        }
        if at == self.len {
            return Ok(Some(self.width));
        }
        let mut hit = Default::default();
        let (mut advance, mut top) = (0., 0.);
        self.layout
            .HitTestTextPosition(at as u32, false, &mut advance, &mut top, &mut hit)?;
        Ok((hit.textPosition == at as u32 && hit.bidiLevel == 0).then_some(advance))
    }
}

impl Source {
    pub(in crate::desktop::translation_layer_paint) unsafe fn fit(
        &self,
        style: &OcrLine,
        text: &[u16],
    ) -> Result<(Fit, PixelRect, Edit)> {
        let mut fit = Fit {
            em: style.em,
            alignment: Alignment::Paragraph,
            fully_visible: true,
        };
        let full = Edit::plain(0..self.width);
        // Unedited rows are raster-only, so preparing a pin never shapes all
        // of the OCR text. A deleted row also needs no DirectWrite work.
        if text.is_empty() {
            return Ok((fit, self.rect, full));
        }
        let factory = crate::desktop::annotation_text::shared_factory()?;
        let format = style.format(&factory, style.em)?;
        let measure = |units: &[u16]| -> Result<Line> {
            let layout = factory.CreateTextLayout(
                units,
                &format,
                self.width as f32,
                self.rect.height as f32,
            )?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(Line {
                layout,
                len: units.len(),
                width: metrics.widthIncludingTrailingWhitespace,
                lines: metrics.lineCount,
            })
        };
        let original = measure(&self.original)?;
        let same = self.original == text;
        let replacement;
        let current = if same {
            &original
        } else {
            replacement = measure(text)?;
            &replacement
        };
        let ratio = self.rect.width as f32 / original.width;
        // A tall OCR box may include descender padding. Long rows provide a
        // reliable width reference even with a few pixels of extra leading.
        let calibrated = (0.8..=1.2).contains(&ratio)
            || (self.original.len() >= 12 && (0.75..=1.25).contains(&ratio));
        if calibrated {
            fit.em *= ratio;
        }
        original.anchor(style, self.rect.height as f32, fit.em / style.em)?;
        let scaled = current.width * (fit.em / style.em);
        // Font calibration depends on the screenshot alone. Never shrink the
        // original line (and hence move the caret) to squeeze in a longer URL.
        if !same && (scaled > self.width as f32 + 0.01 || text.contains(&10)) {
            let available = self.height();
            let (wrapped, lines) = self.layout(&factory, style, text, fit.em, available, true)?;
            let needed = lines * self.rect.height;
            fit.fully_visible = needed <= available;
            let mut full = full;
            full.inks = self.wrapped_inks(text, &wrapped, lines, |at| {
                Ok(original.edge(at)?.map(|x| x * ratio))
            })?;
            return Ok((
                fit,
                PixelRect {
                    width: self.width,
                    height: needed.min(available),
                    ..self.rect
                },
                full,
            ));
        }
        let mut edit = if same {
            Edit::plain(0..0)
        } else if calibrated
            && self.original.iter().chain(text).all(
                |c| matches!(*c, 0x20..=0x7e | 0xa0..=0x24f | 0x2010..=0x2027 | 0x203a | 0x3000..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff60),
            )
        {
            if let Some((edit, width)) = self.insertions(text, &original, current, ratio)? {
                return Ok((fit, PixelRect { width, ..self.rect }, edit));
            }
            self.split(text, &original, current, ratio)?
        } else {
            full
        };
        edit.inks = self.inks(
            text,
            &edit.ink,
            |at| Ok(original.edge(at)?.map(|x| x * ratio)),
            |at| Ok(current.edge(at)?.map(|x| x * (fit.em / style.em))),
        )?;
        let mut occupied = (scaled.ceil() as usize)
            .min(self.width)
            .max(self.rect.width);
        for (span, to) in &edit.moves {
            occupied = occupied.max(to + span.len());
        }
        Ok((
            fit,
            PixelRect {
                width: occupied,
                ..self.rect
            },
            edit,
        ))
    }

    // Keep the original baseline on every wrapped line. A replacement can
    // have completely different ascenders, descenders or fallback fonts.
    pub(in crate::desktop::translation_layer_paint) unsafe fn layout(
        &self,
        factory: &IDWriteFactory,
        style: &OcrLine,
        text: &[u16],
        em: f32,
        height: usize,
        wrap: bool,
    ) -> Result<(IDWriteTextLayout, usize)> {
        let format = style.format(factory, em)?;
        if wrap {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        }
        let layout = factory.CreateTextLayout(text, &format, self.width as f32, height as f32)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m)?;
        let lines = m.lineCount as usize;
        if lines == 0 || lines > text.len() + 1 {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let step = self.rect.height as f32;
        let baseline = if let Some(&baseline) = style.baseline.get() {
            baseline
        } else {
            // No measurable source glyphs, for example an empty draft.
            let mut metrics = vec![DWRITE_LINE_METRICS::default(); lines];
            let mut count = 0;
            layout.GetLineMetrics(Some(&mut metrics), &mut count)?;
            metrics[0].baseline + (step - metrics[0].height) * 0.5
        };
        layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, step, baseline.max(0.))?;
        Ok((layout, lines))
    }

    unsafe fn split(&self, text: &[u16], old: &Line, new: &Line, scale: f32) -> Result<Edit> {
        let prefix = self
            .original
            .iter()
            .zip(text)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.original[prefix..]
            .iter()
            .rev()
            .zip(text[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let start = match (old.edge(prefix)?, new.edge(prefix)?) {
            (Some(a), Some(b)) if ((a - b) * scale).abs() <= 0.5 => {
                self.cut(a * scale).unwrap_or(0)
            }
            _ => 0,
        };
        let rest = Edit::plain(start..self.width);
        if suffix == 0 {
            return Ok(rest);
        }
        let (Some(a), Some(b)) = (old.edge(old.len - suffix)?, new.edge(new.len - suffix)?) else {
            return Ok(rest);
        };
        let Some(from) = self.cut(a * scale) else {
            return Ok(rest);
        };
        let delta = ((b - a) * scale).round() as isize;
        let Some(to) = from.checked_add_signed(delta) else {
            return Ok(rest);
        };
        if from < start
            || to < start
            || to + (self.rect.width - from) > self.width
            || (to == start && prefix + suffix < new.len)
            || ((old.width - a - new.width + b) * scale).abs() > 0.5
        {
            return Ok(rest);
        }
        Ok(Edit {
            ink: start..to,
            inks: Inks::default(),
            moves: (from != to)
                .then_some((from..self.rect.width, to))
                .into_iter()
                .collect(),
        })
    }

    // OCR bounds contain ink, not exact font metrics. Find a nearby blank
    // column; if it is ambiguous, redraw the run rather than slicing a glyph.
    fn cut(&self, x: f32) -> Option<usize> {
        let r = self.rect;
        let col = x.round() as usize;
        if col == 0 || col == r.width {
            return Some(col);
        }
        [col, col - 1, col + 1].into_iter().find(|&at| {
            at > 0
                && at < r.width
                && (r.y..r.bottom()).all(|y| {
                    let i = (y * self.size.0 as usize + r.x + at) * 4;
                    let p = &self.pixels[i..i + 4];
                    p[3] == 255
                        && [p[2], p[1], p[0]]
                            .into_iter()
                            .zip(self.paper)
                            .all(|(a, b)| a.abs_diff(b) <= 18)
                })
        })
    }
}
