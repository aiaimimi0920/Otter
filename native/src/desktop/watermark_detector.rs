//! Blind invisible-watermark inspector (DCT / DWT / LSB) for local image files and clipboard bitmaps,
//! shared by the Watermark Settings detector subtab and the resident Tray shortcut.
use crate::desktop::{clipboard, clipboard_dib, image::Image};
use crate::ui_text::text as tr;
use otter_core::invisible_watermark::{self, Detection};
use std::{io::Cursor, path::Path, path::PathBuf};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*},
        UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
    },
};

const MAX_WEBP_BYTES: u64 = 64 * 1024 * 1024;

pub(in crate::desktop) fn decode_any_image(path: &Path) -> Option<Image> {
    if let Ok(img) = Image::open(path) {
        return Some(img);
    }
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_WEBP_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    decode_webp_bytes(&bytes)
}

fn decode_webp_bytes(bytes: &[u8]) -> Option<Image> {
    let mut dec = image_webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = dec.dimensions();
    let count = crate::viewport::checked_image_bytes(w, h)?;
    let lease = crate::pixels::reserve(count)?;
    let buf_size = dec.output_buffer_size()?;
    let mut raw = vec![0u8; buf_size];
    let has_alpha = dec.has_alpha();
    dec.read_image(&mut raw).ok()?;
    let mut bgra = vec![0u8; count];
    if has_alpha {
        for (src, dst) in raw.chunks_exact(4).zip(bgra.chunks_exact_mut(4)) {
            let a = u32::from(src[3]);
            dst[0] = ((u32::from(src[2]) * a + 127) / 255) as u8;
            dst[1] = ((u32::from(src[1]) * a + 127) / 255) as u8;
            dst[2] = ((u32::from(src[0]) * a + 127) / 255) as u8;
            dst[3] = src[3];
        }
    } else {
        for (src, dst) in raw.chunks_exact(3).zip(bgra.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        }
    }
    Some(Image {
        width: w,
        height: h,
        pixels: crate::pixels::Pixels::from_reserved(bgra, lease),
    })
}

pub(in crate::desktop) unsafe fn pick_image_file(owner: HWND) -> Option<PathBuf> {
    let mut name = vec![0u16; 32768];
    let filter: Vec<u16> = format!(
        "{}\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.tif;*.tiff\0{}\0*.*\0\0",
        tr("file-filter-images"),
        tr("file-filter-all")
    )
    .encode_utf16()
    .collect();
    let mut opts = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut opts).as_bool() {
        return None;
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..len])))
}

pub(in crate::desktop) fn detect_path(path: &Path, key: &str) -> Option<Detection> {
    let _apt = crate::desktop::Apartment::new().ok();
    let img = decode_any_image(path)?;
    invisible_watermark::detect_bgra(&img.pixels, img.width, img.height, key)
}

pub(in crate::desktop) unsafe fn detect_clipboard(owner: HWND, key: &str) -> Option<Detection> {
    let _apt = crate::desktop::Apartment::new().ok();
    let img = read_clipboard_image(owner)?;
    invisible_watermark::detect_bgra(&img.pixels, img.width, img.height, key)
}

unsafe fn read_clipboard_image(owner: HWND) -> Option<Image> {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    OpenClipboard(Some(owner)).ok()?;
    let _g = Guard;
    let png_fmt = RegisterClipboardFormatW(w!("PNG"));
    if png_fmt != 0 {
        if let Some(bytes) = copy_hglobal(png_fmt, 64 * 1024 * 1024) {
            if let Ok(img) = Image::from_encoded(&bytes) {
                return Some(img);
            }
        }
    }
    for fmt in [17u32, 8u32] {
        if let Some(bytes) = copy_hglobal(fmt, 128 * 1024 * 1024) {
            if let Ok(img) = clipboard_dib::decode_with_cancel(&bytes, || false) {
                return Some(img);
            }
        }
    }
    None
}

unsafe fn copy_hglobal(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
    let h = GetClipboardData(format).ok()?;
    let g = HGLOBAL(h.0);
    let size = GlobalSize(g);
    if size == 0 || size > max_bytes {
        return None;
    }
    let ptr = GlobalLock(g);
    if ptr.is_null() {
        return None;
    }
    let out = std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec();
    let _ = GlobalUnlock(g);
    Some(out)
}

pub(in crate::desktop) unsafe fn copy_text(owner: HWND, value: &str) {
    if !value.is_empty() {
        let _ = clipboard::copy_text_checked(owner, value, || IsWindow(Some(owner)).as_bool());
    }
}
