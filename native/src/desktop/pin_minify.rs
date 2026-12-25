//! Double-click minimization changes only the host and presentation, preserving document/history; source pixels are shared and annotations are not baked.
use super::*;
use crate::editor::Tool;
use crate::{
    crop_geometry::Size,
    session_minified::{View, Views},
};
use windows::core::{Error, Result};
use windows::Win32::Graphics::Gdi::ClientToScreen;

unsafe fn strip_minify(hwnd: HWND, state: &State, msg: u32, lp: LPARAM) -> bool {
    // Only blank caption hits gain the Minify action. Client double clicks still
    // belong to annotations, OCR, drawing tools and selection handles.
    let panel = state.tool_panel.get();
    msg == WM_NCLBUTTONDBLCLK
        && state.pin_interaction.get().double_click_action
            == otter_core::pin_interaction_policy::PinDoubleClickAction::Minify
        && state.canvas.borrow().tool == Tool::Select
        && state.canvas.borrow().pin_move_ready()
        && state.inline_text.borrow().is_none()
        && !state.pin_locked.get()
        && IsWindowVisible(panel).as_bool()
        && neuro_mini_ui::owner(panel) == Some(hwnd)
        && crate::desktop::edit_mode::hit_test(hwnd, state, lp) == HTCAPTION as i32
}

pub(super) unsafe fn strip_visibility(hwnd: HWND, state: &State, show: bool) {
    let panel = state.tool_panel.get();
    if !state.lifetime.owns(hwnd) || neuro_mini_ui::owner(panel) != Some(hwnd) {
        return;
    }
    if show {
        if !crate::desktop::group_lock::pin::locks(state).allows_edit()
            || !IsWindowVisible(hwnd).as_bool()
        {
            return;
        }
        crate::desktop::tool_panel::refresh(hwnd);
    }
    let _ = ShowWindow(panel, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
    crate::desktop::pin_ai_spatial::follow(hwnd, state);
}

pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    lp: LPARAM,
) -> Option<LRESULT> {
    if !matches!(msg, WM_NCLBUTTONDBLCLK | WM_LBUTTONDBLCLK) {
        return None;
    }
    let result = if state.canvas.borrow().minified.is_some() {
        super::restore_minified(hwnd, state)
    } else {
        if state.translation_input.edit.borrow().is_some()
            || (!super::dblclick::eligible(state) && !strip_minify(hwnd, state, msg, lp))
        {
            return None;
        }
        let mut point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if msg == WM_LBUTTONDBLCLK && !ClientToScreen(hwnd, &mut point).as_bool() {
            return Some(LRESULT(0));
        }
        super::dblclick::execute(hwnd, state, (point.x, point.y))
    };
    if let Err(error) = result {
        eprintln!("native-minified-toggle: {error}");
    }
    Some(LRESULT(0))
}

pub(in crate::desktop) unsafe fn collapse(
    hwnd: HWND,
    state: &State,
    screen: (i32, i32),
) -> Result<bool> {
    if !super::toggle_guard::allows(state) {
        return Ok(false);
    }
    prepare(hwnd, state)?;
    super::super::pin_edge_hide::clear(hwnd, state);
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect)?;
    let before = PinRect {
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left).max(1) as u32,
        height: (rect.bottom - rect.top).max(1) as u32,
    };
    let dpi = GetDpiForWindow(hwnd).max(1) as f64 / 96.0;
    let (after, size, offset) = geometry(before, screen, dpi)?;
    let (opacity, viewport, restore_strip) = {
        let mut canvas = state.canvas.borrow_mut();
        if canvas.minified.is_some() || !matches!(canvas.tool, Tool::Pan | Tool::Select) {
            return Ok(false);
        }
        canvas.sync_raster_source();
        let image = canvas
            .minified_source
            .as_ref()
            .filter(|source| source.matches(&canvas.editor))
            .map(|source| source.image())
            .or(canvas.image.as_ref())
            .cloned();
        let annotation = View { size, offset };
        let image_view = if let Some(crop) = canvas.editor.crop_view() {
            let sx = size.width / crop.source.rect.width;
            let sy = size.height / crop.source.rect.height;
            View {
                size: Size {
                    width: crop.source.source.width * sx,
                    height: crop.source.source.height * sy,
                },
                offset: (
                    crop.source.rect.x * sx + offset.0,
                    crop.source.rect.y * sy + offset.1,
                ),
            }
        } else if let Some(image) = &image {
            let factor = (size.width / image.width as f64).min(size.height / image.height as f64);
            let fitted = Size {
                width: image.width as f64 * factor,
                height: image.height as f64 * factor,
            };
            View {
                size: fitted,
                offset: (
                    (offset.0 - (size.width - fitted.width) / 2.0)
                        .clamp(0.0, (fitted.width - 100.0).max(0.0)),
                    (offset.1 - (size.height - fitted.height) / 2.0)
                        .clamp(0.0, (fitted.height - 100.0).max(0.0)),
                ),
            }
        } else {
            annotation
        };
        let mut presentation = super::super::canvas::minified::Presentation::restored(
            image,
            Views {
                image: image_view,
                annotations: annotation,
            },
            Size {
                width: 100.0,
                height: 100.0,
            },
            &canvas.editor,
        )?;
        let opacity = canvas.window_opacity;
        let restore_strip = canvas.tool == Tool::Select;
        presentation.restore_strip = restore_strip;
        canvas.minified = Some(presentation);
        canvas.minified_restore = Some(crate::minified_transition::Transition {
            initial: after,
            expanded: before,
            opacity,
            persist_expanded: true,
        });
        canvas.window_opacity = canvas.minified_opacity;
        (opacity, canvas.viewport, restore_strip)
    };
    super::super::pin_anim_player::reconcile(hwnd, state);
    if let Err(error) = present(hwnd, state, after) {
        let mut canvas = state.canvas.borrow_mut();
        canvas.minified = None;
        canvas.minified_restore = None;
        canvas.window_opacity = opacity;
        canvas.viewport = viewport;
        drop(canvas);
        super::preview::finish(hwnd, state, true);
        return Err(error);
    }
    if restore_strip {
        strip_visibility(hwnd, state, false);
    }
    super::super::hit_region::update(hwnd, state)?;
    let _ = InvalidateRect(Some(hwnd), None, false);
    Ok(true)
}

pub(super) unsafe fn prepare(hwnd: HWND, state: &State) -> Result<()> {
    super::animation::stop(hwnd, state);
    if super::preview::active(state) {
        return Err(Error::new(E_FAIL, "Previous preview handoff is incomplete"));
    }
    Ok(())
}

pub(super) unsafe fn present(hwnd: HWND, state: &State, target: PinRect) -> Result<()> {
    // The model has switched to the target form; commit the complete target image/border frame before changing masked-host geometry.
    super::fit_size(hwnd, state, (target.width as i32, target.height as i32));
    if !crate::desktop::pin_image_wipe::active(state) {
        super::preview::begin(hwnd, state, target)?;
    }
    if !super::presentation::apply(hwnd, state, target) {
        return Err(state
            .error
            .borrow()
            .clone()
            .unwrap_or_else(|| Error::new(E_FAIL, "Cannot position minified transition")));
    }
    let (minified, opacity) = {
        let canvas = state.canvas.borrow();
        (canvas.minified.is_some(), canvas.window_opacity)
    };
    crate::desktop::application::chrome::presentation(&state.chrome, hwnd, minified, opacity);
    super::preview::finish(hwnd, state, true);
    Ok(())
}

fn geometry(
    frame: PinRect,
    pointer: (i32, i32),
    scale: f64,
) -> Result<(PinRect, Size, (f64, f64))> {
    if !scale.is_finite() || scale <= 0.0 || frame.width == 0 || frame.height == 0 {
        return Err(Error::new(E_INVALIDARG, "Invalid minified window scale"));
    }
    let size = Size {
        width: frame.width as f64 / scale,
        height: frame.height as f64 / scale,
    };
    let offset = |position: i32, origin: i32, length: f64| {
        (((position as f64 - origin as f64) / scale).clamp(0.0, length) - 50.0)
            .clamp((length - 100.0).min(0.0), (length - 100.0).max(0.0))
    };
    let offset = (
        offset(pointer.0, frame.x, size.width),
        offset(pointer.1, frame.y, size.height),
    );
    let x = frame.x as f64 + (offset.0 * scale + 0.5).floor();
    let y = frame.y as f64 + (offset.1 * scale + 0.5).floor();
    let side = (100.0 * scale + 0.5).floor();
    if !(1.0..=8192.0).contains(&side)
        || side * side > 16_000_000.0
        || x < i32::MIN as f64
        || y < i32::MIN as f64
        || x + side > i32::MAX as f64
        || y + side > i32::MAX as f64
    {
        return Err(Error::new(
            E_INVALIDARG,
            "Minified window geometry overflow",
        ));
    }
    Ok((
        PinRect {
            x: x as i32,
            y: y as i32,
            width: side as u32,
            height: side as u32,
        },
        size,
        offset,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_image_uses_negative_offset_and_physical_rounding() {
        let frame = PinRect {
            x: -120,
            y: -60,
            width: 60,
            height: 30,
        };
        let (mini, _, offset) = geometry(frame, (-90, -45), 1.5).unwrap();
        assert_eq!(offset, (-30.0, -40.0));
        assert_eq!(
            mini,
            PinRect {
                x: -165,
                y: -120,
                width: 150,
                height: 150
            }
        );
        assert!(geometry(frame, (0, 0), f64::NAN).is_err());
        assert!(geometry(
            PinRect {
                x: i32::MAX,
                ..frame
            },
            (i32::MAX, 0),
            1.0
        )
        .is_err());
    }
}
