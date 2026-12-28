//! A bounded checkerboard thumbnail of the committed PBGRA, not a second
//! composition pipeline. Selection marks and drag guides never touch pixels.
use super::*;
use crate::desktop::strip_theme;
use modal_shell::{aa::fill, bgr, controls::Style};

pub(super) fn fit((w, h): (u32, u32), rc: RECT) -> RECT {
    let scale = (f64::from(rc.right - rc.left) / f64::from(w))
        .min(f64::from(rc.bottom - rc.top) / f64::from(h));
    let width = ((f64::from(w) * scale).round() as i32).max(1);
    let height = ((f64::from(h) * scale).round() as i32).max(1);
    let left = (rc.left + rc.right - width) / 2;
    let top = (rc.top + rc.bottom - height) / 2;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn sample(position: i32, extent: i32, size: u32) -> i32 {
    let last = (extent - 1).max(1);
    (position.clamp(0, last) * (size as i32 - 1) + last / 2) / last
}

pub(super) fn source((w, h): (u32, u32), r: RECT, pt: POINT) -> Coord {
    (
        sample(pt.x - r.left, r.right - r.left, w),
        sample(pt.y - r.top, r.bottom - r.top, h),
    )
}

pub(super) struct Thumbnail {
    pub(super) image: Pixels,
    width: i32,
    height: i32,
}

impl Thumbnail {
    pub(super) fn new((w, h): (u32, u32), pixels: &Pixels) -> Option<Self> {
        if crate::viewport::checked_image_bytes(w, h)? != pixels.len() {
            return None;
        }
        let r = fit(
            (w, h),
            RECT {
                right: 768,
                bottom: 512,
                ..Default::default()
            },
        );
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        let len = (width * height * 4) as usize;
        let budget = pixels::reserve(len)?;
        let mut bytes = vec![255; len];
        let columns: Vec<_> = (0..width)
            .map(|x| sample(x, width, w) as usize * 4)
            .collect();
        for (y, row) in bytes.chunks_exact_mut(width as usize * 4).enumerate() {
            let start = sample(y as i32, height, h) as usize * w as usize * 4;
            for (x, dst) in row.chunks_exact_mut(4).enumerate() {
                let i = start + columns[x];
                let bg = if (x / 12 + y / 12) % 2 == 0 { 182 } else { 212 };
                let white = (bg * (255 - u32::from(pixels[i + 3])) + 127) / 255;
                for c in 0..3 {
                    dst[c] = pixels[i + c].min(pixels[i + 3]) + white as u8;
                }
            }
        }
        Some(Self {
            image: Pixels::from_reserved(bytes, budget),
            width,
            height,
        })
    }

    pub(super) unsafe fn draw(&self, dc: HDC, r: RECT) -> bool {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.width,
                biHeight: -self.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        StretchDIBits(
            dc,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            0,
            0,
            self.width,
            self.height,
            Some(self.image.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) > 0
    }
}

impl Dialog<'_> {
    pub(super) unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as u16;
        let style = match id {
            PREVIEW => {
                self.draw_preview(item);
                return;
            }
            LIST => {
                let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
                    self.rows(dc, item);
                    Ok(())
                });
                return;
            }
            MOVE..=MASK => Style::Pill {
                active: self.panel.tool == id,
            },
            VISIBLE => Style::Pill {
                active: self.active.visible,
            },
            LOCK => Style::Pill {
                active: self.active.locked,
            },
            AI => Style::Primary,
            DELETE => Style::Danger,
            _ => Style::Ghost,
        };
        modal_shell::controls::draw(item, style, strip_theme::current().colors().panel);
    }

    unsafe fn rows(&self, dc: HDC, item: &DRAWITEMSTRUCT) {
        let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
        let old_font = SelectObject(dc, HGDIOBJ(font.0 as _));
        SetBkMode(dc, TRANSPARENT);
        let rc = item.rcItem;
        let c = strip_theme::current().colors();
        let inset = modal_shell::px(item.hwndItem, 8);
        let marker = modal_shell::px(item.hwndItem, 3);
        fill(dc, rc, c.panel);
        let y = |i| rc.top + (rc.bottom - rc.top) * i as i32 / ROWS as i32;
        for (i, l) in self
            .stack
            .layers
            .iter()
            .rev()
            .skip(self.first)
            .take(ROWS)
            .enumerate()
        {
            let mut row = RECT {
                top: y(i),
                bottom: y(i + 1),
                ..rc
            };
            let active = l.id == self.stack.selected;
            if active {
                fill(dc, row, c.control);
                fill(
                    dc,
                    RECT {
                        right: row.left + marker,
                        ..row
                    },
                    c.accent,
                );
            }
            // Reserve the status column before truncating a long user-supplied name.
            row.left += inset;
            row.right -= inset;
            let eye = if l.visible { "●" } else { "○" };
            let lock = if l.locked {
                text("pin-layers-locked")
            } else {
                ""
            };
            let percent = (u32::from(l.opacity) * 100 + 127) / 255;
            let mut status: Vec<_> = format!("{lock}  {percent}%  {eye}")
                .encode_utf16()
                .collect();
            let mut width = RECT::default();
            let flags = DT_SINGLELINE | DT_NOPREFIX;
            DrawTextW(dc, &mut status, &mut width, flags | DT_CALCRECT);
            let ink = if l.visible { c.muted } else { c.dim };
            SetTextColor(dc, bgr(if active { c.accent } else { ink }));
            DrawTextW(dc, &mut status, &mut row, flags | DT_RIGHT | DT_VCENTER);
            row.right -= width.right + inset;
            if row.right > row.left {
                SetTextColor(dc, bgr(if active { c.text } else { ink }));
                let mut name: Vec<_> = l.name.encode_utf16().collect();
                DrawTextW(
                    dc,
                    &mut name,
                    &mut row,
                    flags | DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS,
                );
            }
        }
        SelectObject(dc, old_font);
    }
}
