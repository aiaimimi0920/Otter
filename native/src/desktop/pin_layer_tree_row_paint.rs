//! Per-row Direct2D capsule, Godot tree branch guides, drop-zone indicators, and ClearType title rendering.
use super::{gdi_rgb, icons, icons::d2d_color, layout, px, skin, HitPart, Snapshot};
use crate::editor::scene_tree::{DropZone, FlatSceneRow, SceneNodeId, SceneRowKind};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct2D::{Common::*, *},
        Gdi::*,
    },
};

fn selection_ink(_primary: bool) -> u32 {
    if !_primary {
        return neuro_mini_ui::theme::Feedback::Info.ink(crate::desktop::strip_theme::current());
    }
    skin::accent()
}

fn selection_face(primary: bool, hovered: bool) -> (u32, u32) {
    use crate::desktop::{modal_shell::aa::mix, strip_theme};
    use neuro_mini_ui::theme::Feedback;
    if primary {
        let state = skin::interaction(true, hovered, false);
        let style = skin::command(skin::Command::Active, state, false);
        (style.fill, style.ink)
    } else {
        // Additional selection is independent of link colors and drag targets.
        let theme = strip_theme::current();
        let fill = mix(
            theme.colors().panel,
            Feedback::Info.mark(),
            if hovered { 17 } else { 11 },
            100,
        );
        (fill, Feedback::Info.ink(theme))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_row_d2d(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    rr: RECT,
    idx: usize,
    row: &FlatSceneRow,
    snap: &Snapshot,
    s: f32,
    dpi: u32,
) {
    let row_hovered = matches!(
        snap.hover,
        Some(HitPart::Row(i) | HitPart::Expand(i) | HitPart::Eye(i) | HitPart::Lock(i)) if i == idx
    );
    let drop_inside = snap.drop_hint == Some((idx, DropZone::Inside));
    let face = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rr.left as f32 + 0.5 * s,
            top: rr.top as f32 + 0.5 * s,
            right: rr.right as f32 - 0.5 * s,
            bottom: rr.bottom as f32 - 0.5 * s,
        },
        radiusX: 4.0 * s,
        radiusY: 4.0 * s,
    };
    if drop_inside || row.selected {
        let primary = drop_inside || row.primary_selected;
        let (fill, edge) = selection_face(primary, row_hovered);
        brush.SetColor(&d2d_color(fill, 1.0));
        rt.FillRoundedRectangle(&face, brush);
        brush.SetColor(&d2d_color(edge, 1.0));
        let weight = if drop_inside {
            1.4
        } else if primary {
            1.1
        } else {
            1.0
        };
        rt.DrawRoundedRectangle(&face, brush, weight * s, None);
    } else if let Some(link_rgb) = row.link_color.filter(|_| !row_hovered) {
        brush.SetColor(&d2d_color(link_rgb, 0.12));
        rt.FillRoundedRectangle(&face, brush);
        brush.SetColor(&d2d_color(link_rgb, 0.42));
        rt.DrawRoundedRectangle(&face, brush, s, None);
    } else if row_hovered {
        brush.SetColor(&d2d_color(skin::control(), 1.0));
        rt.FillRoundedRectangle(&face, brush);
    }

    if let Some(link_rgb) = row.link_color {
        brush.SetColor(&d2d_color(link_rgb, 1.0));
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rr.left as f32 + 1.0 * s,
                    top: rr.top as f32 + 3.0 * s,
                    right: rr.left as f32 + 3.4 * s,
                    bottom: rr.bottom as f32 - 3.0 * s,
                },
                radiusX: 1.2 * s,
                radiusY: 1.2 * s,
            },
            brush,
        );
    }

    let indent_x = layout::row_indent(rr.left, row.depth, dpi);
    let cy = (rr.top + rr.bottom) as f32 * 0.5;

    if row.depth > 0 {
        brush.SetColor(&d2d_color(skin::edge(), 1.0));
        // A continuing sibling branch occupies its parent's disclosure column.
        let column = |depth| (layout::row_indent(rr.left, depth, dpi) + px(6, dpi)) as f32 + 0.5;
        for depth in 1..row.depth.min(8) {
            if row.ancestor_pipes & (1 << depth) != 0 {
                let x = column(depth - 1);
                rt.DrawLine(
                    D2D_POINT_2F {
                        x,
                        y: rr.top as f32,
                    },
                    D2D_POINT_2F {
                        x,
                        y: rr.bottom as f32,
                    },
                    brush,
                    1.,
                    None,
                );
            }
        }
        let bx = column(row.depth - 1);
        let end_y = if row.is_last_sibling {
            cy
        } else {
            rr.bottom as f32
        };
        rt.DrawLine(
            D2D_POINT_2F {
                x: bx,
                y: rr.top as f32,
            },
            D2D_POINT_2F { x: bx, y: end_y },
            brush,
            1.,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: bx, y: cy },
            D2D_POINT_2F {
                x: indent_x as f32,
                y: cy,
            },
            brush,
            1.,
            None,
        );
    }

    if row.has_children {
        icons::draw_chevron(
            rt,
            brush,
            (indent_x + px(6, dpi)) as f32,
            cy,
            row.expanded,
            s,
            if row.selected {
                selection_ink(row.primary_selected)
            } else {
                skin::muted()
            },
        );
    }

    let dimmed = !row.effective_visible || snap.dragging.as_ref() == Some(&row.id);
    icons::draw_node_icon(
        rt,
        brush,
        (indent_x + px(18, dpi)) as f32,
        cy,
        row,
        dimmed,
        s,
    );

    let lock_cx = rr.right as f32 - 8.0 * s;
    let eye_cx = lock_cx - 15.0 * s;
    if let Some(link_rgb) = row.link_color {
        let link_cx = if row.id == SceneNodeId::Root {
            lock_cx - 14.0 * s
        } else {
            eye_cx - 14.0 * s
        };
        icons::draw_chain_link(rt, brush, link_cx, cy, link_rgb, s);
    }
    if row.id != SceneNodeId::Root {
        icons::draw_eye(
            rt,
            brush,
            eye_cx,
            cy,
            row,
            snap.hover == Some(HitPart::Eye(idx)),
            s,
        );
    }
    icons::draw_lock(
        rt,
        brush,
        lock_cx,
        cy,
        row.locked,
        row_hovered,
        snap.hover == Some(HitPart::Lock(idx)),
        s,
    );

    if let Some((drop_idx, zone @ (DropZone::Before | DropZone::After))) = snap.drop_hint {
        if drop_idx == idx {
            let y = if zone == DropZone::Before {
                rr.top as f32 + 0.5 * s
            } else {
                rr.bottom as f32 + 0.5 * s
            };
            let x0 = (indent_x as f32 + 2.0 * s).min(rr.right as f32 - 4.0 * s);
            brush.SetColor(&d2d_color(skin::accent(), 1.0));
            rt.DrawLine(
                D2D_POINT_2F { x: x0, y },
                D2D_POINT_2F {
                    x: rr.right as f32 - 1.0 * s,
                    y,
                },
                brush,
                1.8 * s,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: x0, y },
                    radiusX: 2.4 * s,
                    radiusY: 2.4 * s,
                },
                brush,
            );
        }
    }
}

pub(super) unsafe fn draw_row_text(
    hdc: HDC,
    rr: RECT,
    row: &FlatSceneRow,
    snap: &Snapshot,
    font: HFONT,
    bold_font: HFONT,
    dpi: u32,
) {
    let indent_x = layout::row_indent(rr.left, row.depth, dpi);
    let text_left = indent_x + px(27, dpi);
    let link_pad = if row.link_color.is_some() {
        px(14, dpi)
    } else {
        0
    };
    // The eye and hover-only lock occupy fixed columns even on unlocked rows.
    let pad = if row.id == SceneNodeId::Root { 16 } else { 31 };
    let right_limit = rr.right - px(pad, dpi) - link_pad;
    if right_limit <= text_left {
        return;
    }
    let _ = SelectObject(
        hdc,
        (if row.kind == SceneRowKind::PinRoot || (row.selected && row.primary_selected) {
            bold_font
        } else {
            font
        })
        .into(),
    );
    let is_dragging = snap.dragging.as_ref() == Some(&row.id);
    let hex = if !row.effective_visible || is_dragging {
        skin::dim()
    } else if row.selected {
        selection_ink(row.primary_selected)
    } else {
        skin::text()
    };
    let _ = SetTextColor(hdc, gdi_rgb(hex));
    let mut tr_rect = RECT {
        left: text_left,
        top: rr.top,
        right: right_limit,
        bottom: rr.bottom,
    };
    let mut wide: Vec<u16> = if !row.expanded && row.has_children {
        format!("{} ({})", row.label, row.child_count)
            .encode_utf16()
            .collect()
    } else {
        row.label.encode_utf16().collect()
    };
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut tr_rect,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}
