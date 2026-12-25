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
        let (x, fmt) = if idx == 0 { (40, &banner) } else { (80, &step) };
        let w = width - x - 40;
        let mut value: Vec<_> = title.encode_utf16().collect();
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
        let headings = measure(&dw, doc, width, cancel)?;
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
        width,
        painter.colors,
        |idx| {
            let image = render(dir, &doc.steps[idx], idx + 1, Some(sizes[idx]), cancel)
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
