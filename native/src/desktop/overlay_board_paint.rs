//! Direct2D canvas overlay helper for `OverlayBoard`: renders Pin's `selection::draw_outline` &
//! `path_handles::draw`, Text/Callout drag previews, fading laser trail, and active eraser ring.
use crate::{
    desktop::{
        overlay_board::{OverlayBoard, OverlaySpecial},
        path_handles, selection,
    },
    editor::Tool,
    viewport::{Point, Viewport},
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

fn c4(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

/// Session chrome only, outside the editor snapshot and the recording overlay.
pub(super) unsafe fn draw_screen_edge(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    pass: bool,
) {
    let size = target.GetSize();
    let rect = D2D_RECT_F {
        left: 1.0,
        top: 1.0,
        right: size.width - 1.0,
        bottom: size.height - 1.0,
    };
    brush.SetColor(&if pass {
        c4(0xCBD0D6, 0.28)
    } else {
        c4(0xD9FF38, 0.65)
    });
    target.DrawRectangle(&rect, brush, 2.0, None);
}

fn to_d2d(p: Point, vp: Viewport) -> D2D_POINT_2F {
    D2D_POINT_2F {
        x: vp.origin.x + p.x * vp.scale,
        y: vp.origin.y + p.y * vp.scale,
    }
}

pub(in crate::desktop) unsafe fn draw_laser_and_cursor(
    board: &OverlayBoard,
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    viewport: Viewport,
    now_ms: u64,
) {
    if board.special == OverlaySpecial::None {
        if let Some(idx) = board.canvas.selected_index() {
            let mut vp = viewport;
            if let Some((d_idx, _, delta)) = board.drag_select {
                if d_idx == idx {
                    vp.origin.x += delta.x * vp.scale;
                    vp.origin.y += delta.y * vp.scale;
                }
            }
            let stroke = board
                .canvas
                .path_drag
                .as_ref()
                .filter(|d| d.index == idx)
                .map_or(&board.canvas.editor.elements()[idx], |d| &d.preview);
            selection::draw_outline(target, brush, stroke, vp);
            path_handles::draw(target, brush, stroke, vp);
        }
    }

    for (width, rgb, factor) in [(9.0f32, 0xFF3D00u32, 0.32f32), (3.0, 0xFFE89E, 1.0)] {
        let mut last = None;
        for p in board.trail.points() {
            let pt = D2D_POINT_2F {
                x: f32::from(p.x),
                y: f32::from(p.y),
            };
            brush.SetColor(&c4(rgb, p.opacity(now_ms) * factor));
            if let Some(prev) = last.filter(|_| p.joined) {
                target.DrawLine(prev, pt, brush, width, None);
            }
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt,
                    radiusX: width * 0.5,
                    radiusY: width * 0.5,
                },
                brush,
            );
            last = Some(pt);
        }
    }

    if board.special == OverlaySpecial::None && board.canvas.tool == Tool::Eraser && board.erasing {
        if let Some(doc) = board.cursor_doc {
            let p = to_d2d(doc, viewport);
            let rad = (board.canvas.editor.style().width() * 0.5 * viewport.scale).max(8.0);
            brush.SetColor(&c4(0xF87171, 0.85));
            target.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: p,
                    radiusX: rad,
                    radiusY: rad,
                },
                brush,
                1.5,
                None,
            );
        }
    }
}
