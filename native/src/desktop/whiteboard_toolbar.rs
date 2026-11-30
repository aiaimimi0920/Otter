//! Draw and hit-test the same client rectangles. No child HWND, capture or focus transfer.
use super::*;
use windows::Win32::Graphics::DirectWrite::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Action {
    #[default]
    Laser,
    Pen,
    Arrow,
    Rect,
    Spot,
    Clear,
    Exit,
}
const TOOLS: [(Action, u8, &str); 7] = [
    (Action::Laser, b'1', "board-tool-laser"),
    (Action::Pen, b'B', "board-tool-pen"),
    (Action::Arrow, b'L', "board-tool-arrow"),
    (Action::Rect, b'R', "board-tool-rect"),
    (Action::Spot, b'O', "board-tool-spot"),
    (Action::Clear, b'E', "board-tool-clear"),
    (Action::Exit, 27, "board-tool-exit"),
];
pub(super) struct Bar {
    pub(super) format: IDWriteTextFormat,
    labels: Vec<Vec<u16>>,
}
impl Bar {
    pub(super) unsafe fn new() -> Result<Self> {
        let format = crate::desktop::annotation_text::shared_factory()?.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            14.,
            w!(""),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(Self {
            format,
            labels: TOOLS
                .iter()
                .map(|(_, _, key)| crate::ui_text::text(key).encode_utf16().collect())
                .collect(),
        })
    }
    fn cell(w: i32, h: i32, i: usize) -> RECT {
        let width = w.min(112 * TOOLS.len() as i32);
        let left = (w - width) / 2;
        RECT {
            left: left + width * i as i32 / TOOLS.len() as i32,
            right: left + width * (i + 1) as i32 / TOOLS.len() as i32,
            top: (h - 32).max(0),
            bottom: h,
        }
    }
    pub(super) fn hit(w: i32, h: i32, x: i16, y: i16) -> Option<Action> {
        TOOLS.iter().enumerate().find_map(|(i, (action, _, _))| {
            let r = Self::cell(w, h, i);
            ((r.left..r.right).contains(&i32::from(x)) && (r.top..r.bottom).contains(&i32::from(y)))
                .then_some(*action)
        })
    }
    pub(super) fn key(k: usize) -> Option<Action> {
        TOOLS
            .iter()
            .find_map(|(a, key, _)| (usize::from(*key) == k).then_some(*a))
    }
    pub(super) unsafe fn draw(
        &self,
        t: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: i32,
        h: i32,
        active: Action,
    ) {
        for (i, (a, _, _)) in TOOLS.iter().enumerate() {
            let r = Self::cell(w, h, i);
            let rect = D2D_RECT_F {
                left: r.left as f32,
                top: r.top as f32,
                right: r.right as f32,
                bottom: r.bottom as f32,
            };
            brush.SetColor(&if *a == active {
                D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.35,
                    b: 0.60,
                    a: 1.,
                }
            } else {
                D2D1_COLOR_F {
                    r: 0.10,
                    g: 0.12,
                    b: 0.15,
                    a: 0.96,
                }
            });
            t.FillRectangle(&rect, brush);
            brush.SetColor(&D2D1_COLOR_F {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            });
            t.DrawText(
                &self.labels[i],
                &self.format,
                &rect,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}
