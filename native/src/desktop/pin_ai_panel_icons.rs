//! Icons are centred on the real 28 DIP slot; no font-dependent glyph fallback.
use super::{d2d_color, PrimarySlot, ToggleKind};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct2D::Common::*, Direct2D::*},
};

pub(in super::super) enum Glyph {
    Toggle(ToggleKind),
    Send,
    Apply,
    Plus,
    Preset,
    Cancel,
    Remove,
    Retry,
    Edit,
}

pub(super) unsafe fn draw_toggle_icon(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    kind: ToggleKind,
    rc: RECT,
    color: u32,
    s: f32,
) {
    draw(rt, brush, Glyph::Toggle(kind), rc, color, s)
}

pub(super) unsafe fn draw_primary_icon(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    slot: PrimarySlot,
    rc: RECT,
    color: u32,
    s: f32,
) {
    let glyph = match slot {
        PrimarySlot::ApplyAll => Glyph::Apply,
        PrimarySlot::SendAll { .. } => Glyph::Send,
        PrimarySlot::Hidden => return,
    };
    draw(rt, brush, glyph, rc, color, s)
}

pub(in super::super) unsafe fn draw(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    glyph: Glyph,
    rc: RECT,
    color: u32,
    s: f32,
) {
    brush.SetColor(&d2d_color(color, 1.0));
    let cx = (rc.left + rc.right) as f32 * 0.5;
    let cy = (rc.top + rc.bottom) as f32 * 0.5;
    let point = |(x, y): (i32, i32)| D2D_POINT_2F {
        x: cx + x as f32 * s,
        y: cy + y as f32 * s,
    };
    let path = |pts: &[(i32, i32)]| {
        for pair in pts.windows(2) {
            rt.DrawLine(point(pair[0]), point(pair[1]), brush, 1.6 * s, None);
        }
    };
    match glyph {
        Glyph::Toggle(ToggleKind::AutoHint) => {
            path(&[
                (-1, -7),
                (1, -2),
                (6, 0),
                (1, 2),
                (-1, 7),
                (-3, 2),
                (-8, 0),
                (-3, -2),
                (-1, -7),
            ]);
            path(&[(5, -8), (5, -4)]);
            path(&[(3, -6), (7, -6)]);
        }
        Glyph::Toggle(ToggleKind::EditorOnPin) => {
            path(&[(-3, 3), (-7, 3), (-7, -6), (3, -6), (3, -3)]);
            path(&[(-2, -2), (7, -2), (7, 6), (-2, 6), (-2, -2)]);
            path(&[(0, 1), (5, 1)]);
        }
        Glyph::Toggle(ToggleKind::FlowPolish) => {
            path(&[(-7, 5), (2, -4), (4, -2), (-5, 7), (-7, 5)]);
            path(&[(-1, -1), (1, 1)]);
            for (x, y) in [(-4, -5), (5, 4), (6, -6)] {
                path(&[(x - 2, y), (x + 2, y)]);
                path(&[(x, y - 2), (x, y + 2)]);
            }
        }
        Glyph::Toggle(ToggleKind::BatchMode) => {
            path(&[(-8, -3), (0, -7), (8, -3), (0, 1), (-8, -3)]);
            for y in [1, 5] {
                path(&[(-8, y - 1), (0, y + 3), (8, y - 1)]);
            }
        }
        Glyph::Toggle(ToggleKind::ExtraExpand) => {
            path(&[(0, -5), (-7, -5), (-7, 7), (5, 7), (5, 0)]);
            path(&[(-1, 1), (7, -7)]);
            path(&[(1, -7), (7, -7), (7, -1)]);
        }
        Glyph::Send => {
            path(&[(-7, -6), (8, 0), (-7, 6), (-4, 0), (-7, -6)]);
            path(&[(-4, 0), (7, 0)]);
        }
        Glyph::Apply => path(&[(-7, 0), (-2, 5), (7, -5)]),
        Glyph::Plus => {
            path(&[(-7, 0), (7, 0)]);
            path(&[(0, -7), (0, 7)]);
        }
        Glyph::Preset => {
            path(&[
                (0, -8),
                (-7, 1),
                (-2, 1),
                (-3, 8),
                (4, -2),
                (-1, -2),
                (0, -8),
            ]);
            path(&[(4, 4), (7, 7), (10, 4)]);
        }
        Glyph::Cancel => rt.FillRectangle(
            &D2D_RECT_F {
                left: cx - 5.0 * s,
                top: cy - 5.0 * s,
                right: cx + 5.0 * s,
                bottom: cy + 5.0 * s,
            },
            brush,
        ),
        Glyph::Remove => {
            path(&[(-5, -5), (5, 5)]);
            path(&[(-5, 5), (5, -5)]);
        }
        Glyph::Retry => {
            path(&[
                (-6, -1),
                (-3, -5),
                (2, -6),
                (6, -3),
                (6, 2),
                (3, 6),
                (-2, 6),
                (-5, 3),
            ]);
            path(&[(-6, -6), (-6, -1), (-1, -1)]);
        }
        Glyph::Edit => {
            path(&[(-6, 6), (-5, 2), (3, -6), (6, -3), (-2, 5), (-6, 6)]);
            path(&[(1, -4), (4, -1)]);
        }
    }
}
