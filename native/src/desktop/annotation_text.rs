//! Native text layout and rendering share DirectWrite; factories are reused per thread and committed layouts are bounded by the window Target cache.
use crate::{
    editor::Stroke,
    text_annotation::TextAnnotation,
    viewport::{Point, Viewport},
};
use std::cell::OnceCell;
use windows::{
    core::{w, Result, HSTRING},
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
};

thread_local! {
    static FACTORY: OnceCell<IDWriteFactory> = const { OnceCell::new() };
}

pub(super) unsafe fn shared_factory() -> Result<IDWriteFactory> {
    FACTORY.with(|slot| {
        if let Some(factory) = slot.get() {
            return Ok(factory.clone());
        }
        let created: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let _ = slot.set(created.clone());
        Ok(created)
    })
}

pub(super) unsafe fn draw_cached(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &Stroke,
    viewport: Viewport,
    cacheable: bool,
    cache: &mut super::effect_cache::annotation_cache::Cache,
) -> Result<()> {
    let Some(text) = &stroke.text else {
        return Ok(());
    };
    let Some(start) = stroke.points.first() else {
        return Ok(());
    };
    let Some(end) = stroke.points.get(1) else {
        return Ok(());
    };
    let box_rect = D2D_RECT_F {
        left: viewport.origin.x + start.x.min(end.x) * viewport.scale,
        top: viewport.origin.y + start.y.min(end.y) * viewport.scale,
        right: viewport.origin.x + start.x.max(end.x) * viewport.scale,
        bottom: viewport.origin.y + start.y.max(end.y) * viewport.scale,
    };
    let radius = if text.geometry().is_some() && stroke.corner_radius > 0.0 {
        (stroke.corner_radius * viewport.scale)
            .min((box_rect.right - box_rect.left).min(box_rect.bottom - box_rect.top) * 0.5)
    } else {
        0.0
    };
    if let Some(crate::stroke_style::Color(r, g, b)) = stroke.fill.filter(|_| stroke.visible_fill())
    {
        let foreground = brush.GetColor();
        brush.SetColor(&D2D1_COLOR_F {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: stroke.paint_alpha.fill(),
        });
        if text.leader_color().is_none() {
            super::text_input::callout::tail(target, brush, stroke, viewport)?;
        }
        if radius > 0.0 {
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: box_rect,
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
            );
        } else {
            target.FillRectangle(&box_rect, brush);
        }
        brush.SetColor(&foreground);
    }
    if let Some((crate::stroke_style::Color(lr, lg, lb), la)) =
        text.leader_color().filter(|(_, a)| *a > 0.0)
    {
        let foreground = brush.GetColor();
        brush.SetColor(&D2D1_COLOR_F {
            r: f32::from(lr) / 255.0,
            g: f32::from(lg) / 255.0,
            b: f32::from(lb) / 255.0,
            a: la,
        });
        super::text_input::callout::tail(target, brush, stroke, viewport)?;
        let border_w = 1.6 * viewport.scale;
        if radius > 0.0 {
            target.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: box_rect,
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
                border_w,
                None,
            );
        } else if text.geometry().is_some() {
            target.DrawRectangle(&box_rect, brush, border_w, None);
        }
        brush.SetColor(&foreground);
    }
    if stroke.paint_alpha.stroke() == 0.0 {
        return Ok(());
    }
    // Shape boxed text in document units, then scale glyphs as a whole. DPI
    // rounding or a different export zoom must not move a soft line break.
    let boxed = text.geometry().is_some();
    let scale = if boxed { 1.0 } else { viewport.scale };
    let width = (end.x - start.x).abs() * scale;
    let height = (end.y - start.y).abs() * scale;
    let layout = cache.text_layout(
        cacheable,
        stroke.annotation_id(),
        text,
        scale,
        width,
        height,
        || layout(text, scale, width, height),
    )?;
    let mut origin = D2D_POINT_2F {
        x: viewport.origin.x + (start.x + text.padding()) * viewport.scale,
        y: viewport.origin.y + (start.y + text.padding()) * viewport.scale,
    };
    let _restore = boxed.then(|| super::render_frame::save_transform(target));
    if boxed {
        let mut m = Default::default();
        target.GetTransform(&mut m);
        m.M31 += origin.x * m.M11 + origin.y * m.M21;
        m.M32 += origin.x * m.M12 + origin.y * m.M22;
        m.M11 *= viewport.scale;
        m.M12 *= viewport.scale;
        m.M21 *= viewport.scale;
        m.M22 *= viewport.scale;
        target.SetTransform(&m);
        origin = D2D_POINT_2F::default();
    }
    target.DrawTextLayout(origin, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    Ok(())
}

pub(super) unsafe fn measure(text: &TextAnnotation) -> Result<Point> {
    let layout = layout(text, 1.0, 1_000_000.0, 1_000_000.0)?;
    measured(text, &layout)
}
pub(super) unsafe fn measured(text: &TextAnnotation, layout: &IDWriteTextLayout) -> Result<Point> {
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
pub(super) unsafe fn layout(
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
pub(super) unsafe fn layout_units(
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_directwrite_metrics_feed_baseline_flip_without_rounding_layout_size() {
        use crate::{crop_geometry::Rect, editor::Editor, raster_flip::Axis};
        for content in ["Otter", "中文标注", "Otter   ", "第一行\r\n第二行"] {
            let text = TextAnnotation::new(content, "Segoe UI", 18.0, false).unwrap();
            let (size, metrics) = unsafe {
                (
                    measure(&text).unwrap(),
                    measure_flip_metrics(&text).unwrap(),
                )
            };
            assert_eq!(size.x, metrics.advance_width.ceil() + 8.0);
            assert!(metrics.baseline_from_top > 4.0 && metrics.baseline_from_top < size.y);
            let mut editor = Editor::default();
            editor
                .insert_text(Point { x: 20.0, y: 30.0 }, size, text)
                .unwrap();
            let source = &editor.elements()[0];
            let frame = Rect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 200.0,
            };
            let vertical = source
                .flipped_with_text_metrics(frame, Axis::Vertical, Some(metrics))
                .unwrap();
            let expected = 200.0 - (30.0 + metrics.baseline_from_top) + 18.0;
            assert!((vertical.points[0].y + metrics.baseline_from_top - expected).abs() < 0.0001);
            let horizontal = source
                .flipped_with_text_metrics(frame, Axis::Horizontal, Some(metrics))
                .unwrap();
            assert!(
                (horizontal.points[0].x + 4.0 - (400.0 - 24.0 - metrics.advance_width)).abs()
                    < 0.0001
            );
            assert_eq!(horizontal.text, source.text);
            assert_eq!(vertical.text, source.text);
        }
        {
            let plain = TextAnnotation::new("Otter", "Segoe UI", 18.0, false).unwrap();
            let spaces = TextAnnotation::new("Otter   ", "Segoe UI", 18.0, false).unwrap();
            let multi = TextAnnotation::new("Otter\r\nSecond", "Segoe UI", 18.0, false).unwrap();
            let a = measure_flip_metrics(&plain).unwrap();
            let b = measure_flip_metrics(&spaces).unwrap();
            let c = measure_flip_metrics(&multi).unwrap();
            assert!(b.advance_width > a.advance_width);
            assert_eq!(a.baseline_from_top, b.baseline_from_top);
            assert_eq!(a.baseline_from_top, c.baseline_from_top);
        }
    }
    #[test]
    fn automatic_measurement_includes_multiline_height_and_trailing_spaces() {
        let single = TextAnnotation::new("你好 Otter", "微软雅黑", 16.0, false).unwrap();
        let multi = TextAnnotation::new("你好 Otter\r\n第二行", "微软雅黑", 16.0, false).unwrap();
        let spaces = TextAnnotation::new("你好 Otter   ", "微软雅黑", 16.0, false).unwrap();
        unsafe {
            let a = measure(&single).unwrap();
            let b = measure(&multi).unwrap();
            let c = measure(&spaces).unwrap();
            assert!(a.x > 8.0 && a.y > 8.0);
            assert!(b.y > a.y);
            assert!(c.x > a.x);
            assert_eq!(c.y, a.y);
        }
    }
}
