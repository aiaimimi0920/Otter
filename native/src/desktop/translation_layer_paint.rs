//! Fit immutable, source-resolution block geometry once; shape the same text on the owning D2D thread at any output density.
use super::{annotation_text, render_frame};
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
    pub(super) fn fit(rect: PixelRect, lines: usize, color: Rgb, text: &str) -> Result<Self> {
        Self::fit_units(rect, lines, color, text.encode_utf16().collect())
    }

    fn fit_units(rect: PixelRect, lines: usize, color: Rgb, text: Vec<u16>) -> Result<Self> {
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
            text,
            fit,
            rect,
            color,
        })
    }

    pub(super) fn draft(
        &self,
        lines: usize,
        units: Vec<u16>,
    ) -> Result<crate::surface_text::Layout> {
        let native = unsafe {
            if self.text == units {
                self.layout()?
            } else {
                Self::fit_units(self.rect, lines, self.color, units.clone())?.layout()?
            }
        };
        crate::surface_text::Layout::from_annotation(native, units)
    }

    pub(super) fn centered(&self) -> bool {
        self.fit.alignment == Alignment::Center
    }

    unsafe fn layout(&self) -> Result<IDWriteTextLayout> {
        let factory = annotation_text::shared_factory()?;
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
        if self.text.is_empty() {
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
        let color = brush.GetColor();
        brush.SetColor(&rgba(self.color, opacity));
        target.DrawTextLayout(
            D2D_POINT_2F {
                x: self.rect.x as f32 + 1.,
                y: self.rect.y as f32 + 1.,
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
