//! Presentation-only mode/peek pill, hover outline and inline focus affordance.
use super::{canvas::Canvas, translation_layer::Layer, translation_layer_paint as text};
use crate::viewport::Point;
use windows::{
    core::Result,
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
};

pub(super) const TIMER: usize = 0x5E0;
pub(super) const INTRO_MS: u32 = 1800;
const ACCENT: [u8; 3] = [56, 189, 248];
const GREEN: [u8; 3] = [74, 222, 128];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Mode,
    Peek,
}

fn rect([left, top, right, bottom]: [f32; 4]) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn contains(rect: D2D_RECT_F, p: Point) -> bool {
    p.x >= rect.left && p.x < rect.right && p.y >= rect.top && p.y < rect.bottom
}

fn buttons(size: Point) -> Option<(D2D_RECT_F, D2D_RECT_F)> {
    if size.x < 72. || size.y < 38. {
        return None;
    }
    let right = size.x - 8.;
    let left = (right - 235.).max(8.);
    let median = left + (right - left) * 0.41;
    Some((
        rect([left, 8., median, 32.]),
        rect([median, 8., right, 32.]),
    ))
}

pub(super) fn hit(canvas: &Canvas, p: Point) -> Option<Button> {
    let (a, b) = buttons(canvas.client_size?)?;
    if contains(a, p) {
        Some(Button::Mode)
    } else if contains(b, p) {
        Some(Button::Peek)
    } else {
        None
    }
}

unsafe fn label(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    area: D2D_RECT_F,
    id: &str,
) -> Result<()> {
    let factory = super::annotation_text::shared_factory()?;
    let format = text::format(&factory, 11.)?;
    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    let value: Vec<_> = crate::ui_text::text(id).encode_utf16().collect();
    target.DrawText(
        &value,
        &format,
        &area,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        DWRITE_MEASURING_MODE_NATURAL,
    );
    Ok(())
}

pub(super) unsafe fn draw(
    viewport: crate::viewport::Viewport,
    layer: &Layer,
    client: Point,
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    let saved = brush.GetColor();
    let result = (|| {
        if !layer.peek() {
            if let Some(position) = layer.editing {
                brush.SetColor(&text::rgba(ACCENT, 1.));
                target.DrawRectangle(&rect(layer.rect(viewport, position)), brush, 1.5, None);
            } else if let Some(position) = layer.hover.and_then(|p| layer.hit(viewport, p)) {
                let area = rect(layer.rect(viewport, position));
                brush.SetColor(&text::rgba(ACCENT, 1.));
                let factory = target.GetFactory()?;
                let dash = factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        dashStyle: D2D1_DASH_STYLE_DASH,
                        ..Default::default()
                    },
                    None,
                )?;
                target.DrawRectangle(&area, brush, 1., &dash);
                let top = if area.top >= 19. {
                    area.top - 19.
                } else {
                    area.bottom + 2.
                };
                let hint = rect([area.left, top, (area.left + 82.).min(client.x), top + 17.]);
                brush.SetColor(&text::rgba([16, 23, 36], 0.94));
                target.FillRectangle(&hint, brush);
                brush.SetColor(&text::rgba(ACCENT, 1.));
                label(target, brush, hint, "translate-edit-hint")?;
            }
            for (position, rendered) in layer.render.0.blocks.iter().enumerate() {
                if rendered.text == layer.blocks.items[position].machine {
                    continue;
                }
                let r = rect(layer.rect(viewport, position));
                brush.SetColor(&text::rgba(GREEN, 1.));
                target.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: r.right - 4.,
                            y: r.top + 4.,
                        },
                        radiusX: 2.,
                        radiusY: 2.,
                    },
                    brush,
                );
            }
        }
        if layer.hover.is_some()
            || layer.peek()
            || layer.opened.elapsed().as_millis() < u128::from(INTRO_MS)
        {
            if let Some((a, b)) = buttons(client) {
                brush.SetColor(&text::rgba([16, 23, 36], 0.93));
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect([a.left, a.top, b.right, b.bottom]),
                        radiusX: 12.,
                        radiusY: 12.,
                    },
                    brush,
                );
                let mode = if layer.mode == super::translation_overrides::Mode::Inpaint {
                    "translate-mode-inpaint"
                } else {
                    "translate-mode-frosted"
                };
                brush.SetColor(&text::rgba([247, 250, 252], 1.));
                label(target, brush, a, mode)?;
                if layer.peek() {
                    brush.SetColor(&text::rgba(ACCENT, 1.));
                }
                label(target, brush, b, "translate-peek-original")?;
            }
        }
        Ok(())
    })();
    brush.SetColor(&saved);
    result
}
