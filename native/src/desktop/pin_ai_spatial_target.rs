//! Resolve active Canvas controls or Whole-Pin target and compute exact screen anchor coordinates
//! for the circular AI prompt button and top-level exploded AI composer capsule.
use super::model::AiTarget;
use crate::desktop::{
    canvas::Canvas, pin_image_wipe, pin_layer_canvas_drag, transform_handle_layout, State,
};
use crate::{
    group_bounds::Bounds,
    ui_text::{self, text as tr},
    viewport::Point,
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GetWindowLongPtrW, GetWindowRect, SetWindowPos, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOP,
            HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            WINDOW_EX_STYLE, WS_EX_TOPMOST,
        },
    },
};

pub(in crate::desktop) fn dip_px(dip: i32, dpi: u32) -> i32 {
    ((i64::from(dip) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

pub(in crate::desktop) unsafe fn topmost_ex_style(owner: HWND) -> WINDOW_EX_STYLE {
    if !owner.is_invalid() && (GetWindowLongPtrW(owner, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0
    {
        WS_EX_TOPMOST
    } else {
        WINDOW_EX_STYLE(0)
    }
}

/// Keep owned O2 floating windows in the exact topmost band of `owner` so orbs, composers,
/// and A/B overlays inside a `WS_EX_TOPMOST` Pin are never occluded behind the Pin itself.
pub(in crate::desktop) unsafe fn sync_popup_z_above_owner(popup: HWND, owner: HWND) -> HWND {
    let owner_topmost = !owner.is_invalid()
        && (GetWindowLongPtrW(owner, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
    if owner_topmost {
        HWND_TOPMOST
    } else {
        let popup_topmost = !popup.is_invalid()
            && (GetWindowLongPtrW(popup, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
        if popup_topmost {
            let _ = SetWindowPos(
                popup,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
        HWND_TOP
    }
}

pub(in crate::desktop) fn eligible_pin(state: &State) -> bool {
    if state.is_art()
        || state.anim_active.get()
        || state.live_pin.get()
        || state.click.active()
        || state.group_hidden.get()
        || state.shake.hidden.get()
        || state.pin_locked.get()
        || state.group_locked.get()
        || pin_image_wipe::active(state)
    {
        return false;
    }
    state.canvas.try_borrow().is_ok_and(|c| {
        c.pinned
            && !c.live_pin
            && !c.crop_mode
            && !c.ruler.enabled
            && c.minified.is_none()
            && c.image.is_some()
    })
}

/// Inspect the current Canvas sub-control, newly created element, or raster-layer selection.
/// Returns `None` when no child control/layer is actively targeted (caller may fall back to `WholePin`).
pub(in crate::desktop) fn current_subcontrol_target(
    canvas: &Canvas,
    recent_element: Option<(usize, u64)>,
) -> Option<(AiTarget, Bounds)> {
    let img_size = canvas
        .editor
        .layers()
        .map(|l| l.size)
        .or_else(|| canvas.image.as_ref().map(|im| (im.width, im.height)))?;

    let selected = canvas.selected_indices_ref();
    let recent_fallback = recent_element
        .filter(|&(idx, rev)| {
            selected.is_empty()
                && rev == canvas.editor.revision()
                && idx < canvas.editor.elements().len()
        })
        .map(|(idx, _)| idx);
    let single_buf;
    let indices: &[usize] = if !selected.is_empty() {
        selected
    } else if let Some(idx) = recent_fallback {
        single_buf = [idx];
        &single_buf
    } else {
        &[]
    };
    if !indices.is_empty() {
        let mut iter = indices.iter().copied();
        let first = iter.next()?;
        let mut union = transform_handle_layout::preview_bounds(canvas, first)?;
        for idx in iter {
            if let Some(b) = transform_handle_layout::preview_bounds(canvas, idx) {
                union.low.x = union.low.x.min(b.low.x);
                union.low.y = union.low.y.min(b.low.y);
                union.high.x = union.high.x.max(b.high.x);
                union.high.y = union.high.y.max(b.high.y);
            }
        }
        let key = indices
            .iter()
            .map(|i| format!("e{i}"))
            .collect::<Vec<_>>()
            .join("+");
        let label = if indices.len() == 1 {
            ui_text::format1("pin-ai-control-item", "index", indices[0] + 1)
        } else {
            ui_text::format1("pin-ai-multi-controls", "count", indices.len())
        };
        let image_bounds = clamp_image_bounds(&union, img_size);
        return Some((
            AiTarget::Controls {
                key,
                indices: indices.to_vec(),
                layer_ids: Vec::new(),
                label,
                image_bounds,
            },
            union,
        ));
    }

    let ids = canvas.editor.selected_layer_ids_for_display();
    if !ids.is_empty() && !(ids.len() == 1 && ids[0] == 1) {
        let layer_bounds = pin_layer_canvas_drag::active_layer_preview_bounds(canvas)
            .or_else(|| selected_pin_layer_bounds(canvas, &ids));
        if let Some(layer_bounds) = layer_bounds {
            let key = ids
                .iter()
                .map(|id| format!("l{id}"))
                .collect::<Vec<_>>()
                .join("+");
            let label = if ids.len() == 1 {
                ui_text::format1("pin-ai-layer-item", "index", ids[0])
            } else {
                ui_text::format1("pin-ai-multi-controls", "count", ids.len())
            };
            let image_bounds = clamp_image_bounds(&layer_bounds, img_size);
            return Some((
                AiTarget::Controls {
                    key,
                    indices: Vec::new(),
                    layer_ids: ids,
                    label,
                    image_bounds,
                },
                layer_bounds,
            ));
        }
    }

    None
}

fn selected_pin_layer_bounds(canvas: &Canvas, layer_ids: &[u64]) -> Option<Bounds> {
    let stack = canvas.editor.pin_layers()?;
    let mut iter = stack
        .layers
        .iter()
        .filter(|l| l.visible && layer_ids.contains(&l.id));
    let first = iter.next()?;
    let mut low = Point {
        x: first.offset.0 as f32,
        y: first.offset.1 as f32,
    };
    let mut high = Point {
        x: low.x + first.size.0 as f32,
        y: low.y + first.size.1 as f32,
    };
    for l in iter {
        let (lx, ly) = (l.offset.0 as f32, l.offset.1 as f32);
        low.x = low.x.min(lx);
        low.y = low.y.min(ly);
        high.x = high.x.max(lx + l.size.0 as f32);
        high.y = high.y.max(ly + l.size.1 as f32);
    }
    Some(Bounds { low, high })
}

fn clamp_image_bounds(bounds: &Bounds, (w, h): (u32, u32)) -> Option<[u32; 4]> {
    if w == 0 || h == 0 {
        return None;
    }
    let x0 = bounds.low.x.floor().max(0.0) as u32;
    let y0 = bounds.low.y.floor().max(0.0) as u32;
    let x1 = (bounds.high.x.ceil().max(0.0) as u32).min(w);
    let y1 = (bounds.high.y.ceil().max(0.0) as u32).min(h);
    let x0 = x0.min(w.saturating_sub(1));
    let y0 = y0.min(h.saturating_sub(1));
    let rw = x1.saturating_sub(x0).max(1);
    let rh = y1.saturating_sub(y0).max(1);
    Some([x0, y0, rw, rh])
}

/// Compute the exact screen pixel top-left origin for the circular AI prompt button (and exploded composer).
/// Offset past the bottom-right scale handle (`+18 DIP`) so both remain unobstructed, and never clamped inside the Pin!
pub(in crate::desktop) unsafe fn screen_orb_origin(
    owner: HWND,
    state: &State,
    target: &AiTarget,
) -> Option<POINT> {
    let dpi = GetDpiForWindow(owner).max(96);
    let side = dip_px(28, dpi).max(20);
    if target.is_whole_pin() {
        let mut rect = RECT::default();
        GetWindowRect(owner, &mut rect).ok()?;
        let outer = crate::desktop::pin_border_style::outer_rect(owner, state, rect, dpi);
        let raw = POINT {
            x: outer.right + dip_px(6, dpi),
            y: outer.bottom - dip_px(14, dpi),
        };
        return Some(clamp_orb_to_work_area(raw, side));
    }

    let (logical_br, has_scale_handle) = {
        let c = state.canvas.try_borrow().ok()?;
        let bounds = target_bounds_on_canvas(&c, target)?;
        let vp = c.viewport;
        let br = Point {
            x: vp.origin.x + bounds.high.x * vp.scale,
            y: vp.origin.y + bounds.high.y * vp.scale,
        };
        let has_scale = transform_handle_layout::all_positions(&c).1.is_some();
        (br, has_scale)
    };
    let scale = dpi as f32 / 96.0;
    let (dx, dy) = if has_scale_handle {
        (dip_px(24, dpi), dip_px(4, dpi))
    } else {
        (dip_px(6, dpi), dip_px(6, dpi))
    };
    let mut pt = POINT {
        x: (logical_br.x * scale).round() as i32 + dx,
        y: (logical_br.y * scale).round() as i32 + dy,
    };
    if !ClientToScreen(owner, &mut pt).as_bool() {
        return None;
    }
    Some(clamp_orb_to_work_area(pt, side))
}

unsafe fn clamp_orb_to_work_area(pt: POINT, side: i32) -> POINT {
    let probe = RECT {
        left: pt.x,
        top: pt.y,
        right: pt.x + 1,
        bottom: pt.y + 1,
    };
    let Ok(work) = crate::desktop::tool_panel::position::work_area(&probe) else {
        return pt;
    };
    POINT {
        x: pt.x.clamp(work.left, (work.right - side).max(work.left)),
        y: pt.y.clamp(work.top, (work.bottom - side).max(work.top)),
    }
}

fn target_bounds_on_canvas(canvas: &Canvas, target: &AiTarget) -> Option<Bounds> {
    match target {
        AiTarget::WholePin => None,
        AiTarget::Controls {
            indices, layer_ids, ..
        } => {
            if !indices.is_empty() {
                let mut iter = indices.iter().copied();
                let first = iter.next()?;
                if first >= canvas.editor.elements().len() {
                    return None;
                }
                let mut union = transform_handle_layout::preview_bounds(canvas, first)?;
                for idx in iter {
                    if idx < canvas.editor.elements().len() {
                        if let Some(b) = transform_handle_layout::preview_bounds(canvas, idx) {
                            union.low.x = union.low.x.min(b.low.x);
                            union.low.y = union.low.y.min(b.low.y);
                            union.high.x = union.high.x.max(b.high.x);
                            union.high.y = union.high.y.max(b.high.y);
                        }
                    }
                }
                return Some(union);
            }
            if !layer_ids.is_empty() {
                if let Some(stack) = canvas.editor.pin_layers() {
                    let mut iter = stack.layers.iter().filter(|l| layer_ids.contains(&l.id));
                    let first = iter.next()?;
                    let mut low = Point {
                        x: first.offset.0 as f32,
                        y: first.offset.1 as f32,
                    };
                    let mut high = Point {
                        x: low.x + first.size.0 as f32,
                        y: low.y + first.size.1 as f32,
                    };
                    for l in iter {
                        let (lx, ly) = (l.offset.0 as f32, l.offset.1 as f32);
                        low.x = low.x.min(lx);
                        low.y = low.y.min(ly);
                        high.x = high.x.max(lx + l.size.0 as f32);
                        high.y = high.y.max(ly + l.size.1 as f32);
                    }
                    return Some(Bounds { low, high });
                }
            }
            None
        }
    }
}

pub(in crate::desktop) fn compose_batch_prompt(
    items: &[(AiTarget, String)],
    img_size: (u32, u32),
) -> String {
    if items.len() == 1 {
        let (target, prompt) = &items[0];
        if let Some([x, y, w, h]) = target.image_bounds() {
            return format!(
                "[Region x={x},y={y},w={w},h={h} on {}x{} image]: {prompt}",
                img_size.0, img_size.1
            );
        }
        return prompt.clone();
    }
    let mut parts = Vec::with_capacity(items.len());
    for (idx, (target, prompt)) in items.iter().enumerate() {
        let n = idx + 1;
        if let Some([x, y, w, h]) = target.image_bounds() {
            parts.push(format!("{n}) [Region x={x},y={y},w={w},h={h}]: {prompt}"));
        } else {
            parts.push(format!("{n}) [{}]: {prompt}", tr("pin-ai-whole-pin")));
        }
    }
    parts.join(" ; ")
}

pub(in crate::desktop) unsafe fn dispatch_pointer_up(
    hwnd: HWND,
    state: &State,
    lp: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use crate::{desktop, editor::Tool};
    use windows::Win32::{
        Foundation::LRESULT,
        Graphics::Gdi::InvalidateRect,
        UI::{
            Input::KeyboardAndMouse::{
                GetCapture, GetKeyState, ReleaseCapture, VK_CONTROL, VK_SHIFT,
            },
            WindowsAndMessaging::GetMessageTime,
        },
    };
    let (before_len, was_marquee, before_tool, changed, after_len, after_rev, crop_mode) = {
        let mut canvas = state.canvas.borrow_mut();
        let before_len = canvas.editor.elements().len();
        let was_marquee = canvas.marquee.is_some();
        let before_tool = canvas.tool;
        let time = canvas.message_clock.advance(GetMessageTime() as u32);
        let changed = canvas.pointer_up_at(
            desktop::procedure::logical_point(hwnd, lp),
            GetKeyState(VK_SHIFT.0 as i32) < 0,
            GetKeyState(VK_CONTROL.0 as i32) < 0,
            time,
        );
        (
            before_len,
            was_marquee,
            before_tool,
            changed,
            canvas.editor.elements().len(),
            canvas.editor.revision(),
            canvas.crop_mode,
        )
    };
    let had_inpaint_draft = state.canvas.borrow().inpaint_draft.is_some();
    if had_inpaint_draft {
        desktop::inpaint_job::finish(hwnd, state, desktop::procedure::logical_point(hwnd, lp));
    }
    desktop::erase_input::submit(hwnd, state);
    desktop::resize_input::submit_pending(hwnd, state);
    desktop::pin_layer_canvas_drag::submit_pending(hwnd, state);
    desktop::crop_apply::submit(hwnd, state);
    if let Err(error) = desktop::crop_window::sync(hwnd, state) {
        eprintln!("native-crop-window: {error}");
    }
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if changed {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    if after_len > before_len {
        super::note_created_element(state, after_len - 1, after_rev);
        super::observe_canvas_selection(hwnd, state, false);
    } else {
        super::clear_recent_element(state);
        let allow_whole = !was_marquee && before_tool != Tool::Eraser && !crop_mode;
        super::observe_canvas_selection(hwnd, state, allow_whole);
    }
    LRESULT(0)
}
