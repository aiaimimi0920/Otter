//! Direct canvas drag, scale, 90-degree rotate, and opacity scrub for a selected raster Layer node in `[ 图层编辑 ]`.
use super::{canvas::Canvas, State};
use crate::{
    editor::{scene_tree::SceneNodeId, Tool},
    group_bounds::Bounds,
    viewport::{Point, Viewport},
};
use otter_runtime::pin_layers::Edit as LayerEdit;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Direct2D::{Common::*, *},
};

pub(super) enum Gesture {
    Move {
        layer_id: u64,
        start_img: Point,
        delta: Point,
        child_indices: Vec<usize>,
    },
    Opacity {
        layer_id: u64,
        start_screen: Point,
        base_opacity: u8,
        delta: f32,
        child_originals: Vec<(usize, f32)>,
    },
    Scale {
        layer_id: u64,
        center_screen: Point,
        start_dist: f32,
        factor: f32,
    },
    Rotate {
        layer_id: u64,
        center_screen: Point,
        start_angle: f32,
        triggered: bool,
    },
}

fn raw_layer_rect_and_opacity(canvas: &Canvas) -> Option<(u64, Bounds, u8)> {
    if !canvas.layer_tree_edit
        || canvas.tool != Tool::Select
        || canvas.crop_mode
        || canvas.ruler.enabled
    {
        return None;
    }
    let ids = canvas.editor.selected_layer_ids_for_display();
    let lid = match canvas.editor.active_scene_node() {
        SceneNodeId::Layer(id) if ids.contains(&id) => id,
        _ => *ids.last()?,
    };
    if let Some(stack) = canvas.editor.pin_layers() {
        let layer = stack.layers.iter().find(|l| l.id == lid)?;
        if !layer.visible || layer.locked {
            return None;
        }
        let mut low = Point {
            x: layer.offset.0 as f32,
            y: layer.offset.1 as f32,
        };
        let mut high = Point {
            x: low.x + layer.size.0 as f32,
            y: low.y + layer.size.1 as f32,
        };
        for selected in stack.layers.iter().filter(|l| ids.contains(&l.id)) {
            let (x, y) = (selected.offset.0 as f32, selected.offset.1 as f32);
            low.x = low.x.min(x);
            low.y = low.y.min(y);
            high.x = high.x.max(x + selected.size.0 as f32);
            high.y = high.y.max(y + selected.size.1 as f32);
        }
        Some((lid, Bounds { low, high }, layer.opacity))
    } else if lid == 1 {
        let layers = canvas.editor.layers()?;
        Some((
            1,
            Bounds {
                low: Point::default(),
                high: Point {
                    x: layers.size.0 as f32,
                    y: layers.size.1 as f32,
                },
            },
            255,
        ))
    } else {
        None
    }
}

pub(super) fn active_layer_preview_bounds(canvas: &Canvas) -> Option<Bounds> {
    let (_, mut b, _) = raw_layer_rect_and_opacity(canvas)?;
    match canvas.layer_canvas_drag.as_ref() {
        Some(Gesture::Move { delta, .. }) => {
            b.low.x += delta.x;
            b.low.y += delta.y;
            b.high.x += delta.x;
            b.high.y += delta.y;
        }
        Some(Gesture::Scale { factor, .. }) => {
            let cx = (b.low.x + b.high.x) * 0.5;
            let cy = (b.low.y + b.high.y) * 0.5;
            let hw = (b.high.x - b.low.x) * 0.5 * *factor;
            let hh = (b.high.y - b.low.y) * 0.5 * *factor;
            b.low = Point {
                x: cx - hw,
                y: cy - hh,
            };
            b.high = Point {
                x: cx + hw,
                y: cy + hh,
            };
        }
        Some(Gesture::Rotate {
            triggered: true, ..
        }) => {
            let cx = (b.low.x + b.high.x) * 0.5;
            let cy = (b.low.y + b.high.y) * 0.5;
            let hw = (b.high.y - b.low.y) * 0.5;
            let hh = (b.high.x - b.low.x) * 0.5;
            b.low = Point {
                x: cx - hw,
                y: cy - hh,
            };
            b.high = Point {
                x: cx + hw,
                y: cy + hh,
            };
        }
        _ => {}
    }
    for &idx in canvas.selected_indices_ref() {
        if let Some(cb) = super::transform_handle_layout::preview_bounds(canvas, idx) {
            b.low.x = b.low.x.min(cb.low.x);
            b.low.y = b.low.y.min(cb.low.y);
            b.high.x = b.high.x.max(cb.high.x);
            b.high.y = b.high.y.max(cb.high.y);
        }
    }
    Some(b)
}

pub(super) fn active_layer_opacity(canvas: &Canvas) -> Option<f32> {
    let (_, _, base) = raw_layer_rect_and_opacity(canvas)?;
    if let Some(Gesture::Opacity {
        base_opacity,
        delta,
        ..
    }) = canvas.layer_canvas_drag.as_ref()
    {
        return Some(((*base_opacity as f32 / 255.0) + *delta).clamp(0.05, 1.0));
    }
    Some((base as f32 / 255.0).clamp(0.05, 1.0))
}

pub(super) unsafe fn draw_layer_outline(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    bounds: Option<Bounds>,
    viewport: Viewport,
) {
    let Some(b) = bounds else { return };
    let rect = D2D_RECT_F {
        left: viewport.origin.x + b.low.x * viewport.scale - 1.0,
        top: viewport.origin.y + b.low.y * viewport.scale - 1.0,
        right: viewport.origin.x + b.high.x * viewport.scale + 1.0,
        bottom: viewport.origin.y + b.high.y * viewport.scale + 1.0,
    };
    brush.SetColor(&D2D1_COLOR_F {
        r: 0.1,
        g: 0.8,
        b: 1.0,
        a: 0.72,
    });
    target.DrawRectangle(&rect, brush, 1.2, None);
}

pub(super) fn pointer_down(canvas: &mut Canvas, screen: Point) -> bool {
    let Some((layer_id, bounds, base_opacity)) = raw_layer_rect_and_opacity(canvas) else {
        return false;
    };
    let (rot, scale, opacity) = super::transform_handle_layout::all_positions(canvas);
    let center_screen = Point {
        x: canvas.viewport.origin.x + (bounds.low.x + bounds.high.x) * 0.5 * canvas.viewport.scale,
        y: canvas.viewport.origin.y + (bounds.low.y + bounds.high.y) * 0.5 * canvas.viewport.scale,
    };
    if rot.is_some_and(|p| (p.x - screen.x).hypot(p.y - screen.y) <= 7.0) {
        let start_angle = (screen.y - center_screen.y).atan2(screen.x - center_screen.x);
        canvas.layer_canvas_drag = Some(Gesture::Rotate {
            layer_id,
            center_screen,
            start_angle,
            triggered: false,
        });
        return true;
    }
    if scale.is_some_and(|p| (p.x - screen.x).abs() <= 7.0 && (p.y - screen.y).abs() <= 7.0) {
        let start_dist = (screen.x - center_screen.x)
            .hypot(screen.y - center_screen.y)
            .max(8.0);
        canvas.layer_canvas_drag = Some(Gesture::Scale {
            layer_id,
            center_screen,
            start_dist,
            factor: 1.0,
        });
        return true;
    }
    let child_indices = canvas.selected_indices();
    if opacity.is_some_and(|p| (p.x - screen.x).hypot(p.y - screen.y) <= 7.0) {
        let child_originals = child_indices
            .iter()
            .map(|&i| (i, canvas.editor.elements()[i].opacity))
            .collect();
        canvas.group_preview = child_indices
            .iter()
            .map(|&i| (i, canvas.editor.elements()[i].clone()))
            .collect();
        canvas.layer_canvas_drag = Some(Gesture::Opacity {
            layer_id,
            start_screen: screen,
            base_opacity,
            delta: 0.0,
            child_originals,
        });
        return true;
    }
    let start_img = canvas.viewport.image_point(screen);
    canvas.group_preview = child_indices
        .iter()
        .map(|&i| (i, canvas.editor.elements()[i].clone()))
        .collect();
    canvas.layer_canvas_drag = Some(Gesture::Move {
        layer_id,
        start_img,
        delta: Point::default(),
        child_indices,
    });
    true
}

pub(super) fn pointer_move(canvas: &mut Canvas, screen: Point) -> bool {
    if !screen.x.is_finite() || !screen.y.is_finite() {
        return false;
    }
    let img_pt = canvas.viewport.image_point(screen);
    let move_axis = canvas.move_axis;
    let Some(gesture) = canvas.layer_canvas_drag.as_mut() else {
        return false;
    };
    let changed = match gesture {
        Gesture::Move {
            start_img,
            delta,
            child_indices,
            ..
        } => {
            let next = move_axis.constrain(Point {
                x: (img_pt.x - start_img.x).round(),
                y: (img_pt.y - start_img.y).round(),
            });
            if next == *delta {
                return false;
            }
            *delta = next;
            let indices = child_indices.clone();
            for (pos, &idx) in indices.iter().enumerate() {
                if let (Some((_, preview)), Some(src)) = (
                    canvas.group_preview.get_mut(pos),
                    canvas.editor.elements().get(idx),
                ) {
                    let mut moved = src.clone();
                    let _ = moved.update_translation_preview(src, next);
                    *preview = moved;
                }
            }
            true
        }
        Gesture::Opacity {
            start_screen,
            delta,
            child_originals,
            ..
        } => {
            let next = (((screen.x - start_screen.x) - (screen.y - start_screen.y)) / 120.0)
                .clamp(-1.0, 1.0);
            if (next - *delta).abs() <= 0.002 {
                return false;
            }
            *delta = next;
            for (pos, (_, preview)) in canvas.group_preview.iter_mut().enumerate() {
                if let Some(&(_, base)) = child_originals.get(pos) {
                    preview.opacity = (base + next).clamp(0.05, 1.0);
                }
            }
            true
        }
        Gesture::Scale {
            center_screen,
            start_dist,
            factor,
            ..
        } => {
            let dist = (screen.x - center_screen.x)
                .hypot(screen.y - center_screen.y)
                .max(4.0);
            let next = (dist / *start_dist).clamp(0.1, 4.0);
            if (next - *factor).abs() <= 0.005 {
                return false;
            }
            *factor = next;
            true
        }
        Gesture::Rotate {
            center_screen,
            start_angle,
            triggered,
            ..
        } => {
            let angle = (screen.y - center_screen.y).atan2(screen.x - center_screen.x);
            let mut diff = (angle - *start_angle).abs();
            if diff > std::f32::consts::PI {
                diff = std::f32::consts::TAU - diff;
            }
            let next = diff >= 0.45;
            if next == *triggered {
                return false;
            }
            *triggered = next;
            true
        }
    };
    if changed {
        let edit = match gesture {
            Gesture::Move { delta, .. } => LayerEdit::Move(delta.x as i32, delta.y as i32),
            Gesture::Scale { factor, .. } => LayerEdit::Scale((*factor * 100.).round() as u32),
            Gesture::Rotate {
                triggered: true, ..
            } => LayerEdit::Rotate90,
            Gesture::Rotate { .. } => {
                canvas.layer_preview = None;
                return true;
            }
            Gesture::Opacity {
                base_opacity,
                delta,
                ..
            } => LayerEdit::Opacity(
                (*base_opacity as f32 + 255. * *delta)
                    .round()
                    .clamp(13., 255.) as u8,
            ),
        };
        super::application::pin_layer_actions::preview::transform(canvas, edit);
    }
    changed
}

pub(super) fn pointer_up(canvas: &mut Canvas, screen: Point) -> bool {
    let _ = pointer_move(canvas, screen);
    let Some(gesture) = canvas.layer_canvas_drag.take() else {
        return false;
    };
    canvas.layer_preview = None;
    canvas.group_preview.clear();
    match gesture {
        Gesture::Move {
            layer_id, delta, ..
        } => {
            let dx = delta.x.round() as i32;
            let dy = delta.y.round() as i32;
            if dx == 0 && dy == 0 {
                return false;
            }
            // The worker prepares child translations and planes together.
            canvas.layer_edit_pending = Some((layer_id, LayerEdit::Move(dx, dy)));
            true
        }
        Gesture::Opacity {
            layer_id,
            base_opacity,
            delta,
            ..
        } => {
            let target_alpha = ((base_opacity as f32 / 255.0) + delta).clamp(0.05, 1.0);
            let next_u8 = (target_alpha * 255.0).round().clamp(13.0, 255.0) as u8;
            if next_u8 != base_opacity {
                canvas.layer_edit_pending = Some((layer_id, LayerEdit::Opacity(next_u8)));
            }
            true
        }
        Gesture::Scale {
            layer_id, factor, ..
        } => {
            let pct = (factor * 100.0).round().clamp(10.0, 400.0) as u32;
            if pct == 100 {
                return false;
            }
            canvas.layer_edit_pending = Some((layer_id, LayerEdit::Scale(pct)));
            true
        }
        Gesture::Rotate {
            layer_id,
            triggered,
            ..
        } => {
            if !triggered {
                return false;
            }
            canvas.layer_edit_pending = Some((layer_id, LayerEdit::Rotate90));
            true
        }
    }
}

pub(super) unsafe fn submit_pending(owner: HWND, state: &State) {
    let pending = state
        .canvas
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| c.layer_edit_pending.take());
    if let Some((layer_id, edit)) = pending {
        super::pin_layer_tree_actions::enqueue_layer_edit(owner, state, layer_id, edit);
    }
}
