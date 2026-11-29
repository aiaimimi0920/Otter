//! Shape the complete line with DirectWrite (including fallback fonts and bidi).
//! Capture outlines once per request, not once per tile.
use super::*;
use std::{cell::RefCell, ffi::c_void, rc::Rc};
use windows::core::{implement, IUnknown, Ref, BOOL};
use windows::Win32::Graphics::DirectWrite::*;

pub(super) struct Run {
    pub path: ID2D1PathGeometry,
    pub baseline: [f32; 2],
}

#[implement(IDWriteTextRenderer)]
struct Collector {
    factory: ID2D1Factory,
    runs: Rc<RefCell<Vec<Run>>>,
}
impl IDWritePixelSnapping_Impl for Collector_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.)
    }
    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe {
            transform
                .as_mut()
                .ok_or_else(invalid)?
                .clone_from(&DWRITE_MATRIX {
                    m11: 1.,
                    m22: 1.,
                    ..Default::default()
                });
        }
        Ok(())
    }
}
impl IDWriteTextRenderer_Impl for Collector_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        _: DWRITE_MEASURING_MODE,
        glyphs: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<'_, IUnknown>,
    ) -> Result<()> {
        unsafe {
            let run = glyphs.as_ref().ok_or_else(invalid)?;
            let face = run.fontFace.as_ref().ok_or_else(invalid)?;
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            face.GetGlyphRunOutline(
                run.fontEmSize,
                run.glyphIndices,
                Some(run.glyphAdvances),
                Some(run.glyphOffsets),
                run.glyphCount,
                run.isSideways.as_bool(),
                run.bidiLevel % 2 != 0,
                &sink,
            )?;
            sink.Close()?;
            self.runs.borrow_mut().push(Run {
                path,
                baseline: [x, y],
            });
        }
        Ok(())
    }
    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<'_, IUnknown>,
    ) -> Result<()> {
        Err(invalid())
    }
    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<'_, IUnknown>,
    ) -> Result<()> {
        Err(invalid())
    }
    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<'_, IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<'_, IUnknown>,
    ) -> Result<()> {
        Err(invalid())
    }
}

pub(super) unsafe fn shape(
    factory: &ID2D1Factory,
    text: &str,
    size: u8,
) -> Result<([f64; 2], Vec<Run>)> {
    let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let format = dwrite.CreateTextFormat(
        windows::core::w!("Segoe UI"),
        None,
        DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        f32::from(size),
        windows::core::w!(""),
    )?;
    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    let units: Vec<_> = text.encode_utf16().collect();
    let layout = dwrite.CreateTextLayout(&units, &format, 65536., 512.)?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut metrics)?;
    let runs = Rc::new(RefCell::new(Vec::new()));
    let renderer: IDWriteTextRenderer = Collector {
        factory: factory.clone(),
        runs: runs.clone(),
    }
    .into();
    layout.Draw(None, &renderer, 0., 0.)?;
    drop(renderer);
    Ok((
        [metrics.width.max(1.) as f64, metrics.height as f64],
        runs.take(),
    ))
}
