//! Neuro semantic colors for panels/controls/text; restore GDI state each time, without cross-frame DC ownership.
use super::*;
use crate::chrome_skin as skin;
#[path = "native_menu_panel_gallery.rs"]
mod gallery;
use crate::image_thumbnail::draw as thumbnail;
unsafe fn fill(dc: HDC, rect: &RECT, color: u32) {
    SetDCBrushColor(dc, COLORREF(color));
    FillRect(dc, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
}
struct Paint(HWND, PAINTSTRUCT);
struct SavedDc(HDC, i32);
impl Drop for SavedDc {
    fn drop(&mut self) {
        unsafe {
            let _ = RestoreDC(self.0, self.1);
        }
    }
}
impl Drop for Paint {
    fn drop(&mut self) {
        unsafe {
            let _ = EndPaint(self.0, &self.1);
        }
    }
}
pub(super) unsafe fn paint(hwnd: HWND, data: &Data) {
    let mut paint = Paint(hwnd, PAINTSTRUCT::default());
    let target = BeginPaint(hwnd, &mut paint.1);
    let mut bounds = RECT::default();
    let result = (|| -> Result<()> {
        GetClientRect(hwnd, &mut bounds)?;
        let Some(frame) = crate::buffered_paint::Frame::begin(target, &paint.1.rcPaint)? else {
            return Ok(());
        };
        paint_frame(frame.dc, bounds, data);
        // Paint last: full-width highlights and scroll tracks reach the client edge.
        SetDCBrushColor(frame.dc, COLORREF(skin::bgr(skin::edge())));
        FrameRect(frame.dc, &bounds, HBRUSH(GetStockObject(DC_BRUSH).0));
        if !data.failed.get() {
            #[cfg(any(test, feature = "test-support"))]
            super::PAINT_OBSERVER.with_borrow_mut(|observer| {
                if let Some(observer) = observer {
                    observer(frame.dc, bounds);
                }
            });
            frame.commit()?;
        }
        Ok(())
    })();
    if result.is_err() {
        data.failed.set(true);
    }
}

unsafe fn paint_frame(dc: HDC, bounds: RECT, data: &Data) {
    let saved = SaveDC(dc);
    if saved == 0 {
        data.failed.set(true);
        return;
    }
    let _saved = SavedDc(dc, saved);
    {
        fill(dc, &bounds, skin::bgr(skin::panel()));
        let bar = data.bar.get();
        if let Some(bar) = bar {
            fill(dc, &bar.track, skin::bgr(skin::low()));
            fill(dc, &bar.thumb, skin::bgr(skin::scroll()));
        }
        SetBkMode(dc, TRANSPARENT);
        SelectObject(dc, data.fonts.object(false));
        if let Some(content) = data.preview.borrow().as_ref() {
            super::preview::paint(dc, content, bounds, data);
            return;
        }
        let mut rows = data.rows.borrow_mut();
        if data.columns.get() == 3 {
            gallery::paint(
                dc,
                data,
                &mut rows,
                bar.map_or(bounds.right, |bar| bar.track.left),
            );
            data.paints.set(data.paints.get().saturating_add(1));
            return;
        }
        if rows.shortcut_width(dc).is_none() {
            data.failed.set(true);
            return;
        }
        let super::text::PaintRows {
            rows, text: texts, ..
        } = &mut *rows;
        let list = crate::native_menu::layout::Layout {
            row: data.row_height,
            columns: 1,
            separators: data.separators.get(),
        };
        let thumbnails = data.thumbnails.get() || rows.iter().any(|r| r.thumbnail.is_some());
        for (index, (row, content)) in rows.iter().zip(texts).enumerate() {
            let mut rect = list.rect(index, bar.map_or(bounds.right, |bar| bar.track.left));
            if rect.top >= bounds.bottom {
                break;
            }
            rect.bottom = rect.bottom.min(bounds.bottom);
            if row.separator {
                rect.top += (rect.bottom - rect.top) / 2;
                rect.bottom = rect.top + 1;
                fill(dc, &rect, skin::bgr(skin::line()));
                continue;
            }
            SetTextColor(
                dc,
                COLORREF(if row.enabled {
                    skin::bgr(skin::text())
                } else {
                    skin::bgr(skin::disabled())
                }),
            );
            if row.focused && row.enabled {
                fill(dc, &rect, skin::bgr(skin::hot()));
                let marker = RECT {
                    right: rect.left + font::scaled(2, data.dpi).max(1),
                    ..rect
                };
                fill(dc, &marker, skin::bgr(skin::accent()));
            }
            let layout = row
                .metrics(data.dpi, data.slim.get(), thumbnails)
                .columns(rect, content.width);
            let (label, shortcut) = content.parts();
            SelectObject(dc, data.fonts.object(false));
            let bg = if row.focused && row.enabled {
                skin::bgr(skin::hot())
            } else {
                skin::bgr(skin::panel())
            };
            if let Some(image) = &row.thumbnail {
                if !thumbnail::draw(dc, layout.mark, image, bg) {
                    data.failed.set(true);
                }
            } else if row.checked {
                let color = if row.enabled {
                    skin::accent()
                } else {
                    skin::disabled()
                };
                draw_check(dc, layout.check, color, data.dpi);
            }
            let ink = SetTextColor(
                dc,
                COLORREF(skin::bgr(if row.enabled {
                    skin::muted()
                } else {
                    skin::disabled()
                })),
            );
            text(dc, shortcut, layout.shortcut, DT_RIGHT | DT_NOPREFIX);
            if row.submenu {
                text(dc, &mut ['›' as u16], layout.arrow, DT_CENTER | DT_NOPREFIX);
            }
            SetTextColor(dc, ink);
            let mut label_rect = layout.label;
            if let Some(rgb) = row.accent.filter(|_| row.thumbnail.is_none()) {
                let dot_d = font::scaled(7, data.dpi).clamp(5, 28);
                let dot_gap = font::scaled(7, data.dpi).max(4);
                if label_rect.right - label_rect.left >= dot_d {
                    let cy = (label_rect.top + label_rect.bottom) / 2;
                    draw_accent_dot(dc, label_rect.left, cy, dot_d, rgb, bg, row.enabled);
                    label_rect.left = (label_rect.left + dot_d + dot_gap).min(label_rect.right);
                }
            }
            SelectObject(dc, data.fonts.object(row.default));
            text(dc, label, label_rect, DT_LEFT);
        }
        data.paints.set(data.paints.get().saturating_add(1));
    }
}

// A geometric tick avoids missing or hairline fallback glyphs in CJK fonts.
unsafe fn draw_check(dc: HDC, slot: RECT, rgb: u32, dpi: u32) {
    let d = font::scaled(10, dpi)
        .min(slot.right - slot.left - 2)
        .min(slot.bottom - slot.top - 2);
    if d < 5 {
        return;
    }
    let left = (slot.left + slot.right - d) / 2;
    let cy = (slot.top + slot.bottom) / 2;
    let pen = CreatePen(
        PS_SOLID,
        font::scaled(2, dpi).max(1),
        COLORREF(skin::bgr(rgb)),
    );
    if !pen.is_invalid() {
        let old = SelectObject(dc, HGDIOBJ(pen.0));
        let _ = Polyline(
            dc,
            &[
                POINT { x: left, y: cy },
                POINT {
                    x: left + d / 3,
                    y: cy + d / 3,
                },
                POINT {
                    x: left + d,
                    y: cy - d / 3,
                },
            ],
        );
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

unsafe fn draw_accent_dot(
    dc: HDC,
    left: i32,
    cy: i32,
    diameter: i32,
    rgb: u32,
    bg_bgr: u32,
    enabled: bool,
) {
    let d = diameter.clamp(5, 32) as usize;
    let mut buf = [0u8; 32 * 32 * 4];
    let (fr, fg, fb) = (
        ((rgb >> 16) & 0xff) as f32,
        ((rgb >> 8) & 0xff) as f32,
        (rgb & 0xff) as f32,
    );
    let (br, bg, bb) = (
        (bg_bgr & 0xff) as f32,
        ((bg_bgr >> 8) & 0xff) as f32,
        ((bg_bgr >> 16) & 0xff) as f32,
    );
    let scale = if enabled { 1.0 } else { 0.45 };
    let center = (d as f32 - 1.0) * 0.5;
    let radius = d as f32 * 0.5 - 0.5;
    for y in 0..d {
        for x in 0..d {
            let dist = (x as f32 - center).hypot(y as f32 - center);
            let a = (radius + 0.5 - dist).clamp(0.0, 1.0) * scale;
            let idx = (y * d + x) * 4;
            buf[idx] = (fb * a + bb * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            buf[idx + 1] = (fg * a + bg * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            buf[idx + 2] = (fr * a + br * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            buf[idx + 3] = 255;
        }
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: d as i32,
            biHeight: -(d as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let _ = StretchDIBits(
        dc,
        left,
        cy - d as i32 / 2,
        d as i32,
        d as i32,
        0,
        0,
        d as i32,
        d as i32,
        Some(buf.as_ptr().cast()),
        &info,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
}

unsafe fn text(dc: HDC, value: &mut [u16], mut rect: RECT, flags: DRAW_TEXT_FORMAT) {
    if value.is_empty() || rect.left >= rect.right || rect.top >= rect.bottom {
        return;
    }
    // Do not use DT_MODIFYSTRING; GDI must not mutate strings reused by later redraws.
    DrawTextW(
        dc,
        value,
        &mut rect,
        flags | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
}
