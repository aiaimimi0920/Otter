//! A bounded viewport into the frozen send image. Alpha is not a privacy
//! boundary: show the exact straight RGB the PNG encoder will transmit, even
//! at alpha 1. Fully transparent storage is never revealed or transmitted.
use super::*;
use crate::desktop::{modal_shell, pin_palette_source::buffer};
use windows::Win32::Graphics::Gdi::*;

pub(super) fn tile(source: &Image, pages: &Pages) -> Result<Image> {
    let [x, y] = pages.origin();
    let w = pages.extent[0].min(source.width - x);
    let h = pages.extent[1].min(source.height - y);
    let (mut bytes, lease) = buffer((w * h * 4) as usize)?;
    for (dy, row) in bytes.chunks_exact_mut(w as usize * 4).enumerate() {
        let offset = (((y + dy as u32) * source.width + x) * 4) as usize;
        let original = &source.pixels[offset..offset + row.len()];
        row.copy_from_slice(original);
        for pixel in row.chunks_exact_mut(4) {
            let a = u32::from(pixel[3]);
            if a == 255 {
                continue;
            }
            if a == 0 {
                pixel.copy_from_slice(&[0, 0, 0, 255]);
            } else {
                for c in &mut pixel[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
                pixel[3] = 255;
            }
        }
    }
    Ok(Image {
        width: w,
        height: h,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

// Use both cards for pixels. On larger monitors grow only by the additional
// space the current image needs, keeping title and footer controls reachable.
pub(super) unsafe fn layout(hwnd: HWND, source: &Image) -> Result<[u32; 2]> {
    let mut work = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut work).ok()?;
    let screen = work.rcWork;
    let mut window = RECT::default();
    GetWindowRect(hwnd, &mut window)?;
    let width = window.right - window.left;
    let height = window.bottom - window.top;
    let mut preview = RECT {
        left: 8,
        top: 28,
        right: 422,
        bottom: 192,
    };
    MapDialogRect(hwnd, &mut preview)?;
    let more = |want: u32, base: i32, room: i32| (want as i32 - base).clamp(0, room.max(0));
    let dw = more(
        source.width.min(1440),
        preview.right - preview.left,
        screen.right - screen.left - width - 32,
    );
    let dh = more(
        source.height.min(900),
        preview.bottom - preview.top,
        screen.bottom - screen.top - height - 32,
    );
    let resize = |h, x, y, w, hgt| {
        SetWindowPos(
            h,
            None,
            x,
            y,
            w,
            hgt,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
        )
    };
    resize(
        hwnd,
        screen.left + (screen.right - screen.left - width - dw) / 2,
        screen.top + (screen.bottom - screen.top - height - dh) / 2,
        width + dw,
        height + dh,
    )?;
    for id in [
        modal_shell::TITLE_ID,
        modal_shell::CLOSE_ID,
        ui::STATUS,
        PREVIOUS,
        COUNT,
        IDCANCEL.0 as u16,
        ui::ACCEPT,
    ] {
        let child = GetDlgItem(Some(hwnd), id.into())?;
        let mut r = RECT::default();
        GetWindowRect(child, &mut r)?;
        let mut p = POINT {
            x: r.left,
            y: r.top,
        };
        ScreenToClient(hwnd, &mut p).ok()?;
        let right = matches!(id, modal_shell::CLOSE_ID | ui::ACCEPT) || id == IDCANCEL.0 as u16;
        let top = matches!(id, modal_shell::CLOSE_ID | modal_shell::TITLE_ID);
        let stretch = matches!(id, modal_shell::TITLE_ID | ui::STATUS | COUNT);
        resize(
            child,
            p.x + if right { dw } else { 0 },
            p.y + if top { 0 } else { dh },
            r.right - r.left + if stretch { dw } else { 0 },
            r.bottom - r.top,
        )?;
    }
    let w = preview.right - preview.left + dw;
    let h = preview.bottom - preview.top + dh;
    let child = GetDlgItem(Some(hwnd), ui::PREVIEW.into())?;
    resize(child, preview.left, preview.top, w, h)?;
    Ok([w.min(1440) as u32, h.min(900) as u32])
}

pub(super) unsafe fn draw(item: &DRAWITEMSTRUCT, tile: &Image) -> Result<bool> {
    let area = item.rcItem;
    let (w, h) = (tile.width as i32, tile.height as i32);
    if area.right - area.left < w || area.bottom - area.top < h {
        return Err(E_FAIL.into());
    }
    let dc = item.hDC;
    let mut clip = RECT::default();
    let region = GetClipBox(dc, &mut clip);
    if region == RGN_ERROR {
        return Err(E_FAIL.into());
    }
    if region == NULLREGION || !IsWindowVisible(item.hwndItem).as_bool() {
        return Ok(false);
    }
    modal_shell::aa::fill(dc, area, modal_shell::BG_CARD);
    let x = (area.left + area.right - w) / 2;
    let y = (area.top + area.bottom - h) / 2;
    let full = region == SIMPLEREGION
        && clip.left <= x
        && clip.top <= y
        && clip.right >= x + w
        && clip.bottom >= y + h;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let rows = SetDIBitsToDevice(
        dc,
        x,
        y,
        tile.width,
        tile.height,
        0,
        0,
        0,
        tile.height,
        tile.pixels.as_ptr().cast(),
        &info,
        DIB_RGB_COLORS,
    );
    if full && rows != h {
        return Err(E_FAIL.into());
    }
    Ok(full)
}
