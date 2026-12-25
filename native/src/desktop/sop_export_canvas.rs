//! Worker-local DirectWrite layout and rasterization for PNG and print. A narrow caption strip
//! is the only extra surface; never allocate a second bitmap the size of the entire guide.
use super::*;
use otter_core::sop_export_long_image::{
    compose_streamed_at_width, fit_step_sizes, plan_long_image, GuideColors, SopExportError, PAPER,
    SCREEN,
};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
    Imaging::*,
};

struct Frame(Pixels);
impl AsRef<[u8]> for Frame {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

struct Heading {
    x: u32,
    w: u32,
    h: u32,
    layout: IDWriteTextLayout,
}

struct Painter {
    factory: ID2D1Factory,
    wic: IWICImagingFactory,
    colors: GuideColors,
}

unsafe fn measure(
    dw: &IDWriteFactory,
    doc: &SopDocument,
    width: u32,
    inside: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Heading>> {
    let locale = match crate::ui_text::current_language() {
        crate::ui_text::DisplayLanguage::SimplifiedChinese => w!("zh-CN"),
        crate::ui_text::DisplayLanguage::English => w!("en-US"),
    };
    let format = |size| -> Result<IDWriteTextFormat> {
        let fmt = dw.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            locale,
        )?;
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        Ok(fmt)
    };
    let (banner, step) = (format(22.)?, format(16.)?);
    let mut headings = Vec::with_capacity(doc.steps.len() + 1);
    for (idx, (title, note)) in std::iter::once((doc.title.trim(), ""))
        .chain(doc.steps.iter().map(|s| (s.title.trim(), s.note.trim())))
        .enumerate()
    {
        check(cancel)?;
        let (x, fmt) = if inside {
            (28, &step)
        } else if idx == 0 {
            (40, &banner)
        } else {
            (80, &step)
        };
        let w = width - x - if inside { 28 } else { 40 };
        let mut value = Vec::new();
        if inside && idx > 0 {
            value.extend(format!("{:02}   ", doc.steps[idx - 1].number(idx - 1)).encode_utf16());
        }
        value.extend(title.encode_utf16());
        if !note.is_empty() && !value.is_empty() {
            value.push(b'\n' as u16);
        }
        let start = value.len();
        value.extend(note.encode_utf16());
        let layout = dw.CreateTextLayout(&value, fmt, w as f32, 16384.)?;
        if start < value.len() {
            let range = DWRITE_TEXT_RANGE {
                startPosition: start as u32,
                length: (value.len() - start) as u32,
            };
            layout.SetFontSize(14., range)?;
            layout.SetFontWeight(DWRITE_FONT_WEIGHT_NORMAL, range)?;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let h = (metrics.height.ceil() as u32).max(1);
        let w = if inside {
            (metrics.width.ceil() as u32 + 4).min(w)
        } else {
            w
        };
        headings.push(Heading { x, w, h, layout });
    }
    Ok(headings)
}

impl Heading {
    unsafe fn paint(
        &self,
        painter: &Painter,
        banner: bool,
        top: u32,
        width: u32,
        canvas: &mut [u8],
    ) -> Result<()> {
        let (w, h) = (self.w, self.h);
        let size = (w * h * 4) as usize;
        let _lease = pixels::reserve(size * 2).ok_or(E_OUTOFMEMORY)?;
        let bmp =
            painter
                .wic
                .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let target = painter.factory.CreateWicBitmapRenderTarget(
            &bmp,
            &D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        let color = |[b, g, r, _]: [u8; 4]| D2D1_COLOR_F {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: b as f32 / 255.,
            a: 1.,
        };
        let brush = target.CreateSolidColorBrush(&color(painter.colors.text), None)?;
        crate::desktop::render_frame::draw(&target, || {
            target.Clear(Some(&if banner {
                color(painter.colors.background)
            } else {
                color(painter.colors.card)
            }));
            target.DrawTextLayout(
                Default::default(),
                &self.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            Ok(())
        })?;
        let mut strip = vec![0; size];
        bmp.CopyPixels(std::ptr::null(), w * 4, &mut strip)?;
        for (row, src) in strip.chunks_exact(w as usize * 4).enumerate() {
            let start = ((top as usize + row) * width as usize + self.x as usize) * 4;
            canvas[start..start + src.len()].copy_from_slice(src);
        }
        Ok(())
    }
}

pub(super) unsafe fn compose(
    doc: &SopDocument,
    dir: &Path,
    print: bool,
    cancel: &AtomicBool,
) -> Result<Image> {
    let original: Vec<_> = doc
        .steps
        .iter()
        .map(|s| {
            let r = viewport(s);
            (r.width, r.height)
        })
        .collect();
    let rough = fit_step_sizes(&original, &[]).map_err(|_| E_INVALIDARG)?;
    let mut width = plan_long_image(&rough)
        .map_err(|_| E_INVALIDARG)?
        .width
        .max(640);
    let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    // Widen before shrinking images to tiny thumbnails for long notes. Measurements are
    // always recomputed at the new width, never truncated to fit an arbitrary line count.
    let (headings, heights, sizes) = loop {
        let headings = measure(&dw, doc, width, false, cancel)?;
        let heights: Vec<_> = headings.iter().map(|h| h.h.saturating_add(20)).collect();
        let result = fit_step_sizes(&original, &heights);
        let readable = result
            .as_ref()
            .is_ok_and(|sizes| sizes.iter().zip(&rough).all(|(s, r)| s.1 >= r.1.min(112)));
        if readable || width >= 2128 {
            break (headings, heights, result.map_err(|_| E_OUTOFMEMORY)?);
        }
        width = (width * 2).min(2128);
    };
    let painter = Painter {
        factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
        wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
        colors: if print { PAPER } else { SCREEN },
    };
    let result = compose_streamed_at_width(
        &sizes,
        &heights,
        &doc.steps
            .iter()
            .enumerate()
            .map(|(i, step)| step.number(i))
            .collect::<Vec<_>>(),
        width,
        painter.colors,
        |idx| {
            let image = render(dir, &doc.steps[idx], 0, Some(sizes[idx]), cancel)
                .ok_or(SopExportError::Geometry)?;
            Ok(Frame(image.pixels))
        },
        |plan, canvas| {
            for (idx, heading) in headings.iter().enumerate() {
                if cancel.load(Ordering::Acquire) {
                    return Err(SopExportError::Geometry);
                }
                let top = if idx == 0 {
                    24
                } else {
                    plan.cards[idx - 1].y + 10
                };
                heading
                    .paint(&painter, idx == 0, top, plan.width, canvas)
                    .map_err(|_| SopExportError::Geometry)?;
            }
            Ok(())
        },
    );
    check(cancel)?;
    let (width, height, pixels, _) = result.map_err(|e| match e {
        SopExportError::Budget => E_OUTOFMEMORY,
        _ => E_FAIL,
    })?;
    Ok(Image {
        width,
        height,
        pixels,
    })
}

const GAP: u32 = 24;

// Use the exact crop and resampling math of the outline, including point-only clicks.
fn anchor(step: &SopStep, view: SopRect, w: u32, h: u32, lw: u32, lh: u32) -> Option<(u32, u32)> {
    if !step.marked {
        return Some((12, h - lh - 10));
    }
    let ((x, y), control) = marker(step, view, w, h)?;
    let radius = (w.min(h) / 3).clamp(3, 16);
    let r = control.unwrap_or_else(|| {
        let (left, top) = (x.saturating_sub(2 * radius), y.saturating_sub(radius));
        SopRect {
            x: left,
            y: top,
            width: (x + 2 * radius + 1).min(w) - left,
            height: (y + radius + 1).min(h) - top,
        }
    });
    let cx = (r.x + r.width / 2)
        .saturating_sub(lw / 2)
        .clamp(10, w - lw - 10);
    let cy = (r.y + r.height / 2)
        .saturating_sub(lh / 2)
        .clamp(10, h - lh - 10);
    // Side placement keeps the other rows of a navigation menu visible. If a long
    // note leaves no free side, minimize overlap rather than obscuring the click.
    let candidates = [
        ((r.right() + 12).min(w - lw - 10), cy),
        (r.x.saturating_sub(12 + lw).max(10), cy),
        (cx, (r.bottom() + 12).min(h - lh - 10)),
        (cx, r.y.saturating_sub(12 + lh).max(10)),
    ];
    candidates.into_iter().min_by_key(|&(a, b)| {
        let dx = (a + lw + 12)
            .min(r.right())
            .saturating_sub(a.saturating_sub(12).max(r.x));
        let dy = (b + lh + 12)
            .min(r.bottom())
            .saturating_sub(b.saturating_sub(12).max(r.y));
        (
            (a..a + lw).contains(&x) && (b..b + lh).contains(&y),
            dx * dy,
        )
    })
}

// Sample only the two touching edges. A contrasting 8px rule between two 8px
// margins stays legible even if one screenshot is light and the next is dark.
fn separator(out: &mut [u8], start: usize, stride: usize, next: &[u8]) {
    let first = start - GAP as usize * stride;
    let edges = out[first - stride..first]
        .chunks_exact(4)
        .chain(next[..stride].chunks_exact(4));
    let light = edges
        .filter(|p| u32::from(p[0]) + 2 * u32::from(p[1]) + u32::from(p[2]) >= 512)
        .count()
        >= stride / 4;
    let pale = [246, 235, 220, 255];
    let dark = [78, 55, 35, 255];
    let (pad, rule) = if light { (pale, dark) } else { (dark, pale) };
    for (y, row) in out[first..start].chunks_exact_mut(stride).enumerate() {
        let color = if (8..16).contains(&y) { rule } else { pad };
        for p in row.chunks_exact_mut(4) {
            p.copy_from_slice(&color);
        }
    }
}

/// A bounded strip with one floating callout per frame and no external heading.
pub(super) unsafe fn inline(doc: &SopDocument, dir: &Path, cancel: &AtomicBool) -> Result<Image> {
    let views: Vec<_> = doc.steps.iter().map(viewport).collect();
    if views.iter().any(|r| r.width == 0 || r.height == 0) {
        return Err(E_INVALIDARG.into());
    }
    let aspect: f64 = views.iter().map(|r| r.height as f64 / r.width as f64).sum();
    let separators = GAP * views.len().saturating_sub(1) as u32;
    let max_width = ((16384 - separators - views.len() as u32) as f64 / aspect) as u32;
    let mut width = views
        .iter()
        .map(|r| r.width)
        .max()
        .unwrap_or(0)
        .clamp(640, 1600)
        .min(max_width);
    if width < 96 {
        return Err(E_OUTOFMEMORY.into());
    }
    let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let (heights, mut headings) = loop {
        let heights: Vec<_> = views
            .iter()
            .map(|r| (r.height * width / r.width).max(1))
            .collect();
        let headings = measure(&dw, doc, width, true, cancel)?;
        if headings[1..]
            .iter()
            .zip(&heights)
            .all(|(label, &h)| label.h + 40 <= h)
        {
            break (heights, headings);
        }
        if width >= max_width.min(2128) {
            return Err(E_INVALIDARG.into());
        }
        width = (width * 2).min(max_width).min(2128);
    };
    let height = heights.iter().sum::<u32>() + separators;
    let len = otter_core::viewport::checked_image_bytes(width, height).ok_or(E_INVALIDARG)?;
    let lease = pixels::reserve(len).ok_or(E_OUTOFMEMORY)?;
    let mut out = vec![0; len];
    let painter = Painter {
        factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
        wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
        colors: SCREEN,
    };
    let mut top = 0;
    for (i, step) in doc.steps.iter().enumerate() {
        check(cancel)?;
        let h = heights[i];
        let label = &mut headings[i + 1];
        let frame = render(dir, step, 0, Some((width, h)), cancel).ok_or(E_FAIL)?;
        if i > 0 {
            top += GAP;
        }
        let start = (top * width * 4) as usize;
        if i > 0 {
            separator(&mut out, start, width as usize * 4, &frame.pixels);
        }
        out[start..start + frame.pixels.len()].copy_from_slice(&frame.pixels);
        let (left, offset_y) =
            anchor(step, views[i], width, h, label.w + 32, label.h + 20).ok_or(E_INVALIDARG)?;
        label.x = left + 16;
        let y = top + offset_y + 10;
        for row in y - 10..y + label.h + 10 {
            let offset = ((row * width + left) * 4) as usize;
            for (x, pixel) in out[offset..offset + ((label.w + 32) * 4) as usize]
                .chunks_exact_mut(4)
                .enumerate()
            {
                pixel.copy_from_slice(if x < 4 {
                    &[56, 255, 217, 255]
                } else if row == y - 10 || row == y + label.h + 9 || x == label.w as usize + 31 {
                    &[130, 116, 99, 255]
                } else {
                    &SCREEN.card
                });
            }
        }
        label.paint(&painter, false, y, width, &mut out)?;
        top += h;
    }
    Ok(Image {
        width,
        height,
        pixels: Pixels::from_reserved(out, lease),
    })
}
