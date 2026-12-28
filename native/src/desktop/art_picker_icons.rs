//! DPI-sized line glyphs. The buttons retain their localized accessible names.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Search,
    Clear,
    Close,
    Node,
    Return,
    Blocked,
    Failed,
    Loading,
    Empty,
}

impl Glyph {
    pub(super) unsafe fn draw(self, dc: HDC, cx: i32, cy: i32, size: i32, ink: u32) {
        let pen = CreatePen(PS_SOLID, ((size + 5) / 11).max(1), bgr(ink));
        if pen.is_invalid() {
            return;
        }
        let previous = SelectObject(dc, pen.into());
        let brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let at = |x: i32, y: i32| POINT {
            x: cx + ((x * size) as f32 / 24.).round() as i32,
            y: cy + ((y * size) as f32 / 24.).round() as i32,
        };
        let line = |x, y, x2, y2| {
            let _ = Polyline(dc, &[at(x, y), at(x2, y2)]);
        };
        let circle = |x: i32, y: i32, radius: i32| {
            let a = at(x - radius, y - radius);
            let b = at(x + radius, y + radius);
            let _ = Ellipse(dc, a.x, a.y, b.x + 1, b.y + 1);
        };
        match self {
            Self::Search | Self::Empty => {
                circle(-2, -2, 7);
                line(3, 3, 10, 10);
                if matches!(self, Self::Empty) {
                    line(-5, -2, 1, -2);
                }
            }
            Self::Clear => {
                circle(0, 0, 10);
                line(-4, -4, 4, 4);
                line(-4, 4, 4, -4);
            }
            Self::Close => {
                line(-7, -7, 8, 8);
                line(-7, 7, 8, -8);
            }
            Self::Node => {
                for x in [-9, 2] {
                    for y in [-9, 2] {
                        let a = at(x, y);
                        let b = at(x + 7, y + 7);
                        let _ = RoundRect(dc, a.x, a.y, b.x + 1, b.y + 1, 3, 3);
                    }
                }
            }
            Self::Return => {
                let _ = Polyline(dc, &[at(8, -7), at(8, 3), at(-8, 3)]);
                let _ = Polyline(dc, &[at(-3, -2), at(-8, 3), at(-3, 8)]);
            }
            Self::Blocked => {
                circle(0, 0, 9);
                line(-6, 6, 6, -6);
            }
            Self::Failed => {
                circle(0, 0, 9);
                line(0, -5, 0, 1);
                line(0, 4, 0, 6);
            }
            Self::Loading => {
                circle(0, 0, 9);
                let _ = Polyline(dc, &[at(0, -5), at(0, 0), at(4, 3)]);
            }
        }
        SelectObject(dc, brush);
        SelectObject(dc, previous);
        let _ = DeleteObject(pen.into());
    }
}
