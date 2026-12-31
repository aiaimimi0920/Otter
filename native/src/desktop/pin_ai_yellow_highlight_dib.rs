//! 32-bit premultiplied PBGRA DIB section presenter, alpha border/fill rasterizers,
//! thumbnail blitter, and `@rXXXX` badge painter for `YellowHighlightOverlay`.
use super::super::target::{dip_px, sync_popup_z_above_owner};
use crate::desktop::{image::Image, pin_layer_tree_paint::gdi_rgb};
use crate::win_prelude::gdi::*;
use windows::core::{w, Error, Result};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, SetWindowPos, UpdateLayeredWindow, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_SHOWWINDOW, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE,
};

pub(super) const YELLOW_RGB: [u8; 3] = [0x38, 0xd4, 0xff]; // #ffd438 in BGR
const BADGE_BG_HEX: u32 = 0x18160d;
const YELLOW_HEX: u32 = 0xffd438;
const TEXT_SOFT_HEX: u32 = 0xfff3b0;

pub(super) unsafe fn present_dib(
    hwnd: HWND,
    owner: HWND,
    pos: POINT,
    (w, h): (i32, i32),
    paint: impl FnOnce(HDC, &mut [u8]),
) -> Result<()> {
    let screen_dc = GetDC(None);
    if screen_dc.is_invalid() {
        return Err(Error::from_win32());
    }
    let mem_dc = CreateCompatibleDC(Some(screen_dc));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
    let dib = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
    let old = SelectObject(mem_dc, dib.into());
    if !bits.is_null() {
        let buf = core::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        paint(mem_dc, buf);
    }
    let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    let size = SIZE { cx: w, cy: h };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(
        hwnd,
        Some(screen_dc),
        Some(&pos),
        Some(&size),
        Some(mem_dc),
        Some(&src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    let z = sync_popup_z_above_owner(hwnd, owner);
    let _ = SetWindowPos(
        hwnd,
        Some(z),
        pos.x,
        pos.y,
        w,
        h,
        SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
    );
    let _ = SelectObject(mem_dc, old);
    let _ = DeleteObject(dib.into());
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(None, screen_dc);
    Ok(())
}

fn set_premul(px: &mut [u8], bgr: [u8; 3], a: u8) {
    let alpha = u32::from(a);
    px[0] = ((u32::from(bgr[0]) * alpha + 127) / 255) as u8;
    px[1] = ((u32::from(bgr[1]) * alpha + 127) / 255) as u8;
    px[2] = ((u32::from(bgr[2]) * alpha + 127) / 255) as u8;
    px[3] = a;
}

pub(super) fn fill_alpha_rect(buf: &mut [u8], (w, h): (i32, i32), rc: RECT, bgr: [u8; 3], a: u8) {
    let x0 = rc.left.clamp(0, w);
    let y0 = rc.top.clamp(0, h);
    let x1 = rc.right.clamp(0, w);
    let y1 = rc.bottom.clamp(0, h);
    for y in y0..y1 {
        let row = (y * w) as usize;
        for x in x0..x1 {
            let idx = (row + x as usize) * 4;
            set_premul(&mut buf[idx..idx + 4], bgr, a);
        }
    }
}

pub(super) fn stroke_alpha_rect(
    buf: &mut [u8],
    (w, h): (i32, i32),
    rc: RECT,
    t: i32,
    bgr: [u8; 3],
    a: u8,
) {
    let top = RECT {
        left: rc.left,
        top: rc.top,
        right: rc.right,
        bottom: (rc.top + t).min(rc.bottom),
    };
    let bot = RECT {
        left: rc.left,
        top: (rc.bottom - t).max(rc.top),
        right: rc.right,
        bottom: rc.bottom,
    };
    let lft = RECT {
        left: rc.left,
        top: rc.top,
        right: (rc.left + t).min(rc.right),
        bottom: rc.bottom,
    };
    let rgt = RECT {
        left: (rc.right - t).max(rc.left),
        top: rc.top,
        right: rc.right,
        bottom: rc.bottom,
    };
    for edge in [top, bot, lft, rgt] {
        fill_alpha_rect(buf, (w, h), edge, bgr, a);
    }
}

pub(super) fn blit_thumbnail_opaque(
    buf: &mut [u8],
    (w, h): (i32, i32),
    box_rc: RECT,
    image: &Image,
) {
    if image.width == 0 || image.height == 0 {
        return;
    }
    let bw = (box_rc.right - box_rc.left).max(1) as f32;
    let bh = (box_rc.bottom - box_rc.top).max(1) as f32;
    let scale = (bw / image.width as f32)
        .min(bh / image.height as f32)
        .max(0.01);
    let tw = ((image.width as f32 * scale).round() as i32).clamp(1, box_rc.right - box_rc.left);
    let th = ((image.height as f32 * scale).round() as i32).clamp(1, box_rc.bottom - box_rc.top);
    let ox = box_rc.left + ((box_rc.right - box_rc.left) - tw) / 2;
    let oy = box_rc.top + ((box_rc.bottom - box_rc.top) - th) / 2;
    let max_sx = image.width.saturating_sub(1) as u64;
    let max_sy = image.height.saturating_sub(1) as u64;
    for dy in 0..th {
        let py = oy + dy;
        if py < 0 || py >= h {
            continue;
        }
        let sy = ((dy as u64 * image.height as u64) / th as u64).min(max_sy) as usize;
        for dx in 0..tw {
            let px = ox + dx;
            if px < 0 || px >= w {
                continue;
            }
            let sx = ((dx as u64 * image.width as u64) / tw as u64).min(max_sx) as usize;
            let s_idx = (sy * image.width as usize + sx) * 4;
            let d_idx = ((py * w + px) as usize) * 4;
            let sa = u32::from(image.pixels[s_idx + 3]);
            let bg_part = ((0x18 * (255 - sa) + 127) / 255) as u8;
            buf[d_idx] = image.pixels[s_idx].saturating_add(bg_part);
            buf[d_idx + 1] = image.pixels[s_idx + 1].saturating_add(bg_part);
            buf[d_idx + 2] = image.pixels[s_idx + 2].saturating_add(bg_part);
            buf[d_idx + 3] = 255;
        }
    }
}

pub(super) unsafe fn draw_uid_badge(
    mem: HDC,
    buf: &mut [u8],
    (w, h): (i32, i32),
    uid: &str,
    extra_label: Option<&str>,
    dpi: u32,
) {
    let text = match extra_label {
        Some(lbl) => format!("{uid} · {lbl}"),
        None => uid.to_owned(),
    };
    let pad = dip_px(4, dpi);
    let bh = dip_px(20, dpi).min(h - pad);
    let bw = if extra_label.is_some() {
        (w - pad * 2).max(dip_px(40, dpi))
    } else {
        dip_px(56, dpi).min((w - pad * 2).max(24))
    };
    if bw <= 8 || bh <= 8 {
        return;
    }
    let badge = RECT {
        left: pad,
        top: pad,
        right: (pad + bw).min(w),
        bottom: (pad + bh).min(h),
    };
    let bg_bgr = [
        (BADGE_BG_HEX & 0xff) as u8,
        ((BADGE_BG_HEX >> 8) & 0xff) as u8,
        ((BADGE_BG_HEX >> 16) & 0xff) as u8,
    ];
    fill_alpha_rect(buf, (w, h), badge, bg_bgr, 245);
    stroke_alpha_rect(buf, (w, h), badge, 1, YELLOW_RGB, 250);

    let font = CreateFontW(
        -dip_px(11, dpi),
        0,
        0,
        0,
        FW_BOLD.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Consolas"),
    );
    let old_font = SelectObject(mem, font.into());
    SetBkMode(mem, TRANSPARENT);
    let fg = if extra_label.is_some() {
        TEXT_SOFT_HEX
    } else {
        YELLOW_HEX
    };
    SetTextColor(mem, gdi_rgb(fg));
    let mut text_rc = RECT {
        left: badge.left + dip_px(4, dpi),
        top: badge.top,
        right: badge.right - dip_px(4, dpi),
        bottom: badge.bottom,
    };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        mem,
        &mut wide,
        &mut text_rc,
        DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    let _ = SelectObject(mem, old_font);
    let _ = DeleteObject(font.into());

    for y in badge.top.clamp(0, h)..badge.bottom.clamp(0, h) {
        let row = (y * w) as usize;
        for x in badge.left.clamp(0, w)..badge.right.clamp(0, w) {
            buf[(row + x as usize) * 4 + 3] = 248;
        }
    }
}
