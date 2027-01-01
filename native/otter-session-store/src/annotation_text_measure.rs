//! Pure DirectWrite text measurement shared by annotation rendering and capture history vector persistence.
use crate::{text_annotation::TextAnnotation, viewport::Point};
use std::cell::OnceCell;
use windows::{
    core::{w, Result, HSTRING},
    Win32::Graphics::DirectWrite::*,
};

thread_local! {
    static FACTORY: OnceCell<IDWriteFactory> = const { OnceCell::new() };
}

pub unsafe fn shared_factory() -> Result<IDWriteFactory> {
    FACTORY.with(|slot| {
        if let Some(factory) = slot.get() {
            return Ok(factory.clone());
        }
        let created: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let _ = slot.set(created.clone());
        Ok(created)
    })
}

pub unsafe fn measure(text: &TextAnnotation) -> Result<Point> {
    let layout = layout(text, 1.0, 1_000_000.0, 1_000_000.0)?;
    measured(text, &layout)
}

pub unsafe fn measured(text: &TextAnnotation, layout: &IDWriteTextLayout) -> Result<Point> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut metrics)?;
    Ok(Point {
        x: text
            .geometry()
            .map_or(metrics.widthIncludingTrailingWhitespace.ceil() + 8.0, |b| {
                b.width()
            }),
        y: (metrics.height.ceil() + 2.0 * text.padding()).max(
            text.geometry()
                .map_or(0.0, crate::text_annotation::TextBox::min_height),
        ),
    })
}

/// Use the same font and layout settings as rendering; return only numeric values, never COM objects across threads.
pub fn measure_flip_metrics(text: &TextAnnotation) -> Result<crate::editor::TextFlipMetrics> {
    // All COM interfaces, UTF-16 buffers, and output arrays are locally owned; native calls retain no borrows.
    unsafe {
        let layout = layout(text, 1.0, 1_000_000.0, 1_000_000.0)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let mut count = 0;
        // An empty-buffer probe usually returns E_NOT_SUFFICIENT_BUFFER but still writes the required line count.
        let probe = layout.GetLineMetrics(None, &mut count);
        if count == 0 {
            probe?;
        }
        if count == 0 || count as usize > crate::text_annotation::MAX_TEXT_UNITS + 1 {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "Invalid text line count",
            ));
        }
        let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
        layout.GetLineMetrics(Some(&mut lines), &mut count)?;
        let baseline = lines[0].baseline + text.padding();
        let layout_height = metrics.height + 2.0 * text.padding();
        if !metrics.widthIncludingTrailingWhitespace.is_finite()
            || metrics.widthIncludingTrailingWhitespace < 0.0
            || !baseline.is_finite()
            || baseline < 0.0
            || !layout_height.is_finite()
            || layout_height <= 0.0
        {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "Invalid text flip metrics",
            ));
        }
        Ok(crate::editor::TextFlipMetrics {
            advance_width: text
                .geometry()
                .map_or(metrics.widthIncludingTrailingWhitespace, |b| {
                    b.width() - 2.0 * b.padding()
                }),
            left_inset: text.padding(),
            baseline_from_top: baseline,
            layout_height,
        })
    }
}

pub unsafe fn layout(
    text: &TextAnnotation,
    scale: f32,
    width: f32,
    height: f32,
) -> Result<IDWriteTextLayout> {
    layout_units(
        text,
        scale,
        width,
        height,
        &text.content().encode_utf16().collect::<Vec<_>>(),
    )
}

pub unsafe fn layout_units(
    text: &TextAnnotation,
    scale: f32,
    width: f32,
    height: f32,
    content: &[u16],
) -> Result<IDWriteTextLayout> {
    let factory = shared_factory()?;
    let format = factory.CreateTextFormat(
        // PCWSTR font names cannot represent NUL; display uses the valid prefix/system fallback while the model preserves the original value.
        &HSTRING::from(
            text.family()
                .split('\0')
                .next()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or("Segoe UI"),
        ),
        None,
        if text.bold() {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            DWRITE_FONT_WEIGHT_MEDIUM
        },
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        text.font_size() * scale,
        w!("zh-CN"),
    )?;
    format.SetWordWrapping(if text.geometry().is_some() {
        DWRITE_WORD_WRAPPING_WRAP
    } else {
        DWRITE_WORD_WRAPPING_NO_WRAP
    })?;
    format.SetTextAlignment(match text.align_h() {
        crate::text_annotation::TextAlignH::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
        crate::text_annotation::TextAlignH::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
        crate::text_annotation::TextAlignH::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
    })?;
    if height < 500_000.0 {
        format.SetParagraphAlignment(match text.align_v() {
            crate::text_annotation::TextAlignV::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            crate::text_annotation::TextAlignV::Middle => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            crate::text_annotation::TextAlignV::Bottom => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
        })?;
    }
    let inset = 2.0 * text.padding() * scale;
    factory.CreateTextLayout(
        content,
        &format,
        (text.geometry().map_or(width, |b| b.width() * scale) - inset).max(1.0),
        (height - inset).max(1.0),
    )
}
