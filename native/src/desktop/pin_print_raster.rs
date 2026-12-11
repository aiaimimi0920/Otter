//! Shared printer/DIB renderer: flatten alpha over white and send source-resolution slices to GDI.
use super::{image::Image, pin_print_spooler::check};
use otter_core::{print_ink_saver::InkSaver, print_page_plan::Rect};
use std::sync::atomic::AtomicBool;
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY},
        Graphics::Gdi::*,
    },
};

pub(super) fn paper_slice(
    image: &Image,
    source: Rect,
    ink: bool,
    stop: &AtomicBool,
) -> Result<Image> {
    if source.x.saturating_add(source.w) > image.width
        || source.y.saturating_add(source.h) > image.height
    {
        return Err(E_INVALIDARG.into());
    }
    sample(image, source, source.w, source.h, ink, stop)
}

pub(super) fn sample(
    image: &Image,
    source: Rect,
    w: u32,
    h: u32,
    ink: bool,
    stop: &AtomicBool,
) -> Result<Image> {
    if w == 0
        || h == 0
        || source.w == 0
        || source.h == 0
        || source
            .x
            .checked_add(source.w)
            .is_none_or(|end| end > image.width)
        || source
            .y
            .checked_add(source.h)
            .is_none_or(|end| end > image.height)
        || crate::viewport::checked_image_bytes(image.width, image.height)
            .is_none_or(|expected| image.pixels.len() < expected)
    {
        return Err(E_INVALIDARG.into());
    }
    let size =
        crate::viewport::checked_image_bytes(w, h).ok_or_else(|| Error::from(E_INVALIDARG))?;
    let mut budget = crate::pixels::reserve(size).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| Error::from(E_OUTOFMEMORY))?;
    if !budget.grow_to(data.capacity()) {
        return Err(E_OUTOFMEMORY.into());
    }
    data.resize(size, 0);
    let mut col_offsets = Vec::with_capacity(w as usize);
    for x in 0..w {
        let col =
            source.x + u32::try_from(u64::from(x) * u64::from(source.w) / u64::from(w)).unwrap();
        col_offsets.push(col as usize * 4);
    }
    let mut saver = InkSaver::new();
    let dst_stride = w as usize * 4;
    for (y, dst_row) in data.chunks_exact_mut(dst_stride).enumerate() {
        check(stop)?;
        let row = (source.y
            + u32::try_from(u64::from(y as u32) * u64::from(source.h) / u64::from(h)).unwrap())
            as usize
            * image.width as usize
            * 4;
        for (&col_off, dst) in col_offsets.iter().zip(dst_row.chunks_exact_mut(4)) {
            let at = row + col_off;
            dst.copy_from_slice(&saver.paper(image.pixels[at..at + 4].try_into().unwrap(), ink));
        }
    }
    check(stop)?;
    Ok(Image {
        width: w,
        height: h,
        pixels: crate::pixels::Pixels::from_reserved(data, budget),
    })
}

struct Saved(HDC, i32);
impl Drop for Saved {
    fn drop(&mut self) {
        let _ = unsafe { RestoreDC(self.0, self.1) };
    }
}
struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

pub(super) fn render_page_to_dc(
    dc: HDC,
    image: &Image,
    target: Rect,
    footer: Option<(Rect, &str)>,
    [left, top]: [u32; 2],
    dpi_y: u32,
) -> Result<()> {
    if image.width == 0
        || image.height == 0
        || target.w == 0
        || target.h == 0
        || crate::viewport::checked_image_bytes(image.width, image.height)
            .is_none_or(|expected| image.pixels.len() < expected)
    {
        return Err(E_INVALIDARG.into());
    }
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return Err(E_FAIL.into());
        }
        let _saved = Saved(dc, saved);
        if SetStretchBltMode(dc, HALFTONE) == 0 || !SetBrushOrgEx(dc, 0, 0, None).as_bool() {
            return Err(E_FAIL.into());
        }
        let bitmap = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: image.width as i32,
                biHeight: -(image.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let x = |v| v as i32 - left as i32;
        let y = |v| v as i32 - top as i32;
        let rows = StretchDIBits(
            dc,
            x(target.x),
            y(target.y),
            target.w as i32,
            target.h as i32,
            0,
            0,
            image.width as i32,
            image.height as i32,
            Some(image.pixels.as_ptr().cast()),
            &bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        if rows == 0 || rows == -1 {
            return Err(E_FAIL.into());
        }
        if let Some((rect, text)) = footer {
            draw_footer(dc, x(rect.x + rect.w / 2), y(rect.y), dpi_y, text)?;
        }
    }
    Ok(())
}

unsafe fn draw_footer(dc: HDC, x: i32, y: i32, dpi_y: u32, text: &str) -> Result<()> {
    let font = Font(CreateFontW(
        -(dpi_y.div_ceil(8) as i32),
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY,
        0,
        w!("Segoe UI"),
    ));
    if font.0.is_invalid() {
        return Err(E_FAIL.into());
    }
    let old = SelectObject(dc, font.0.into());
    if old.is_invalid() {
        return Err(E_FAIL.into());
    }
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x343434));
    SetTextAlign(dc, TA_CENTER);
    let drawn = TextOutW(dc, x, y, &text.encode_utf16().collect::<Vec<_>>()).as_bool();
    SelectObject(dc, old);
    if drawn {
        Ok(())
    } else {
        Err(E_FAIL.into())
    }
}
