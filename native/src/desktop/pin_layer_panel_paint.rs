//! A bounded checkerboard thumbnail of the committed PBGRA, not a second
//! composition pipeline. Selection marks and drag guides never touch pixels.
use super::*;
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

    unsafe fn draw(&self, dc: HDC, r: RECT) {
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
        );
    }
}

impl Dialog<'_> {
    pub(super) unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as u16;
        let style = match id {
            PREVIEW | LIST => {
                let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
                    fill(dc, item.rcItem, modal_shell::bg_modal());
                    if id == LIST {
                        self.rows(dc, item);
                    } else {
                        let r = fit(self.stack.size, item.rcItem);
                        self.preview.draw(dc, r);
                        self.guides(dc, r);
                    }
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
        let bg = if id >= UNDO || id == IDCANCEL.0 as u16 {
            modal_shell::BG_FOOTER
        } else {
            modal_shell::BG_CARD
        };
        modal_shell::controls::draw(item, style, bg);
    }

    unsafe fn rows(&self, dc: HDC, item: &DRAWITEMSTRUCT) {
        let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
        let old_font = SelectObject(dc, HGDIOBJ(font.0 as _));
        SetBkMode(dc, TRANSPARENT);
        let rc = item.rcItem;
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
                fill(dc, row, modal_shell::bg_field());
                fill(
                    dc,
                    RECT {
                        right: row.left + 3,
                        ..row
                    },
                    modal_shell::accent(),
                );
            }
            let color = if active {
                modal_shell::accent()
            } else if l.visible {
                modal_shell::text_main()
            } else {
                modal_shell::text_muted()
            };
            SetTextColor(dc, bgr(color));
            let eye = if l.visible { "●" } else { "○" };
            let lock = if l.locked {
                text("pin-layers-locked")
            } else {
                ""
            };
            let percent = (u32::from(l.opacity) * 100 + 127) / 255;
            let mut label: Vec<_> = format!("{eye}  {percent}%  {lock} {}", l.name)
                .encode_utf16()
                .collect();
            row.left += modal_shell::px(item.hwndItem, 8);
            DrawTextW(
                dc,
                &mut label,
                &mut row,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
        SelectObject(dc, old_font);
    }

    unsafe fn guides(&self, dc: HDC, r: RECT) {
        let scale_x = f64::from(r.right - r.left) / f64::from(self.stack.size.0);
        let scale_y = f64::from(r.bottom - r.top) / f64::from(self.stack.size.1);
        let map = |(x, y): Coord| POINT {
            x: r.left + (f64::from(x) * scale_x).round() as i32,
            y: r.top + (f64::from(y) * scale_y).round() as i32,
        };
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        IntersectClipRect(dc, r.left, r.top, r.right, r.bottom);
        SetBkMode(dc, TRANSPARENT);
        let draw = |path: &[Coord], radius: u32, rgb, close| {
            if path.is_empty() {
                return;
            }
            let mut points: Vec<_> = path.iter().copied().map(map).collect();
            if close {
                points.push(points[0]);
            }
            if points.len() == 1 {
                points.push(POINT {
                    x: points[0].x + 1,
                    y: points[0].y,
                });
            }
            let width = ((2.0 * f64::from(radius) * scale_x).round() as i32).clamp(2, 1024);
            let pen = CreatePen(PS_SOLID, width, bgr(rgb));
            if !pen.is_invalid() {
                let old = SelectObject(dc, pen.into());
                if !old.is_invalid() {
                    let _ = Polyline(dc, &points);
                    SelectObject(dc, old);
                }
                let _ = DeleteObject(pen.into());
            }
        };
        let edge = |(x, y): Coord, (u, v): Coord, rgb| {
            draw(&[(x, y), (u, y), (u, v), (x, v)], 0, rgb, true)
        };
        let accent = modal_shell::accent();
        match &self.panel.selection {
            Some(Selection::Box {
                x,
                y,
                width,
                height,
            }) => edge(
                (*x as i32, *y as i32),
                ((x + width) as i32 - 1, (y + height) as i32 - 1),
                accent,
            ),
            Some(Selection::Lasso(path)) => draw(path, 0, accent, true),
            Some(Selection::Paint(strokes)) => {
                for (radius, path) in strokes {
                    draw(path, *radius, accent, false);
                }
            }
            None => {}
        }
        if let Some(Drag::Canvas(path)) = &self.drag {
            let a = path[0];
            let b = path[path.len() - 1];
            match self.panel.tool {
                MOVE => {
                    let x = self.active.offset.0 + b.0 - a.0;
                    let y = self.active.offset.1 + b.1 - a.1;
                    edge(
                        (x, y),
                        (
                            x + self.active.size.0 as i32 - 1,
                            y + self.active.size.1 as i32 - 1,
                        ),
                        0x38c6ff,
                    );
                }
                BOX => edge(a, b, accent),
                LASSO => draw(path, 0, accent, true),
                BRUSH => draw(path, self.panel.radius, self.panel.rgb, false),
                ERASE => draw(path, self.panel.radius, 0x89929b, false),
                _ => draw(path, self.panel.radius, accent, false),
            }
        }
        let _ = RestoreDC(dc, saved);
    }
}
