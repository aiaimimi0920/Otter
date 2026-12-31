//! Double-click policies do not acquire an alternate window-close or clipboard authority.
use super::{minify, presentation, toggle_guard, PinRect, State};
use crate::desktop::copy_job;
use otter_core::pin_interaction_policy::PinDoubleClickAction as Action;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SendMessageW, WM_CLOSE};

pub(super) fn eligible(state: &State) -> bool {
    let canvas = state.canvas.borrow();
    canvas.pinned
        && canvas.tool == crate::editor::Tool::Pan
        && !canvas.crop_mode
        && state.inline_text.borrow().is_none()
}

pub(super) unsafe fn execute(hwnd: HWND, state: &State, point: (i32, i32)) -> Result<bool> {
    match state.pin_interaction.get().double_click_action {
        Action::Minify => minify::collapse(hwnd, state, point),
        Action::Close => Ok(close(hwnd, state)),
        Action::CopyAndClose => {
            if !can_close(hwnd, state) {
                return Ok(false);
            }
            copy_job::start_close_on_confirmation(hwnd, state);
            Ok(true)
        }
        Action::ToggleActualSize => toggle_actual(hwnd, state, point),
        Action::None => Ok(false),
    }
}

unsafe fn can_close(hwnd: HWND, state: &State) -> bool {
    state.lifetime.owns(hwnd)
        && !state.pin_locked.get()
        && eligible(state)
        && state.canvas.borrow().minified.is_none()
        && super::can_close_idle_pin(state)
}

unsafe fn close(hwnd: HWND, state: &State) -> bool {
    if can_close(hwnd, state) {
        SendMessageW(hwnd, WM_CLOSE, None, None);
        true
    } else {
        false
    }
}

pub(in crate::desktop) unsafe fn copy_confirmed(hwnd: HWND, state: &State) {
    // A lock, new mode or a changed policy can supersede the gesture while a
    // clipboard owner is busy. The copy itself remains an ordinary publication.
    if state.pin_interaction.get().double_click_action == Action::CopyAndClose {
        close(hwnd, state);
    }
}

fn actual_size(state: &State) -> Option<(u32, u32)> {
    let canvas = state.canvas.borrow();
    let display = state.resolved_display.borrow();
    let (image, editor) = match display.as_ref() {
        Some(frame) => (&frame.image, frame.editor.as_deref()),
        None => (canvas.image.as_ref()?, Some(&canvas.editor)),
    };
    let (width, height) = if let Some(crop) = editor.and_then(|e| e.crop_view()) {
        let source = crop.source;
        let count =
            |length: f64, full: f64, pixels: u32| (length / full * f64::from(pixels)).ceil();
        (
            count(source.rect.width, source.source.width, image.width),
            count(source.rect.height, source.source.height, image.height),
        )
    } else {
        (f64::from(image.width), f64::from(image.height))
    };
    if !(1.0..=8192.0).contains(&width)
        || !(1.0..=8192.0).contains(&height)
        || width * height > 16_777_216.0
    {
        return None;
    }
    Some((width as u32, height as u32))
}

unsafe fn toggle_actual(hwnd: HWND, state: &State, point: (i32, i32)) -> Result<bool> {
    if !toggle_guard::allows(state) || state.pin_locked.get() {
        return Ok(false);
    }
    minify::prepare(hwnd, state)?;
    let Some(size) = actual_size(state) else {
        return Ok(false);
    };
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect)?;
    let before = PinRect {
        x: rect.left,
        y: rect.top,
        width: rect.right.saturating_sub(rect.left).max(1) as u32,
        height: rect.bottom.saturating_sub(rect.top).max(1) as u32,
    };
    let previous = (before.width, before.height) == size;
    let target = if previous {
        state.last_pre_actual_rect.get()
    } else {
        anchored(before, point, size)
    };
    if target.is_some_and(|target| presentation::apply(hwnd, state, target)) {
        state
            .last_pre_actual_rect
            .set((!previous).then_some(before));
        state.pin_zoom.set(Default::default());
        Ok(true)
    } else {
        Ok(false)
    }
}

fn anchored(before: PinRect, point: (i32, i32), (width, height): (u32, u32)) -> Option<PinRect> {
    let axis = |pos: i32, mouse: i32, old: u32, new: u32| {
        let start = (f64::from(mouse)
            - (f64::from(mouse) - f64::from(pos)) * f64::from(new) / f64::from(old))
        .round();
        (start >= f64::from(i32::MIN) && start + f64::from(new) <= f64::from(i32::MAX))
            .then_some(start as i32)
    };
    Some(PinRect {
        x: axis(before.x, point.0, before.width, width)?,
        y: axis(before.y, point.1, before.height, height)?,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_dblclick_actual_size_tracks_physical_anchor_with_negative_monitor_coordinates() {
        let prior = PinRect {
            x: -600,
            y: -300,
            width: 640,
            height: 480,
        };
        assert_eq!(
            anchored(prior, (-500, -201), (320, 240)),
            Some(PinRect {
                x: -550,
                y: -251,
                width: 320,
                height: 240
            })
        );
        assert!(anchored(
            PinRect {
                x: i32::MAX,
                ..prior
            },
            (i32::MAX, 0),
            (320, 240)
        )
        .is_none());
    }
}
