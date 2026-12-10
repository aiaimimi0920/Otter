//! Pin zoom and opacity change only window presentation, without re-decoding source images or writing edit history.
use super::State;
use crate::{pin_geometry::PinRect, viewport::Point};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::InvalidateRect,
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
#[path = "pin_minified.rs"]
mod minified;
pub(super) use minified::restore as restore_minified;
#[path = "pin_dblclick_dispatch.rs"]
pub(super) mod dblclick;
#[path = "pin_minify.rs"]
mod minify;
pub(super) use minify::dispatch as dispatch_minified;
#[path = "pin_minified_input.rs"]
mod minified_input;
#[path = "pin_toggle_guard.rs"]
mod toggle_guard;
pub(super) use minified_input::dispatch as dispatch_minified_input;
#[path = "pin_zoom_animation.rs"]
pub(super) mod animation;
#[path = "pin_move_escape.rs"]
mod move_escape;
#[path = "pin_move_preview.rs"]
pub(super) mod movement;
#[path = "pin_zoom_present.rs"]
pub(super) mod presentation;
#[path = "pin_zoom_preview.rs"]
pub(super) mod preview;
#[path = "pin_zoom_stationary.rs"]
pub(super) mod stationary;
pub use animation::wheel;

/// USER32 may raise the clicked, parked image HWND without moving the masked host.
/// Keep the frame immediately above its host in the existing band, below the
/// visible editing tools. Do this before the move so no wrong-order frame is shown.
pub(super) unsafe fn constrain_frame_order(frame: HWND, lp: LPARAM) {
    let Some(pos) = (lp.0 as *mut WINDOWPOS).as_mut() else {
        return;
    };
    if pos.flags.contains(SWP_NOZORDER)
        || pos.hwndInsertAfter == HWND_TOPMOST
        || pos.hwndInsertAfter == HWND_NOTOPMOST
    {
        return;
    }
    let Ok(owner) = GetWindow(frame, GW_OWNER) else {
        return;
    };
    // Live hosts also own ordinary rings, but their window data is not State.
    if GetClassLongPtrW(owner, GCLP_WNDPROC) != super::procedure::window_proc as *const () as usize
    {
        return;
    }
    let Some(state) = (GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State).as_ref() else {
        return;
    };
    let strip = state.tool_panel.get();
    if state.lifetime.owns(owner)
        && IsWindowVisible(strip).as_bool()
        && GetWindow(strip, GW_OWNER).ok() == Some(owner)
        && neuro_mini_ui::is_toolbar(strip)
    {
        if let Ok(previous) = GetWindow(owner, GW_HWNDPREV) {
            if previous == frame {
                pos.flags |= SWP_NOZORDER;
            } else {
                pos.hwndInsertAfter = previous;
            }
        }
    }
}

pub(super) unsafe fn close_on_escape(hwnd: HWND, state: &State, lp: LPARAM) -> bool {
    let close = can_close_on_escape(state, lp);
    if close {
        // Release the model borrow first, then reclaim the host, panel, and application node through the existing WM_CLOSE path.
        SendMessageW(hwnd, WM_CLOSE, None, None);
    }
    close
}

pub(super) unsafe fn can_close_on_escape(state: &State, lp: LPARAM) -> bool {
    // Held/combined keys still only cancel operations; cancelling a draft must not continue deleting other pins.
    lp.0 & (1 << 30) == 0
        && ![VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|key| GetKeyState(key.0 as i32) < 0)
        && can_close_idle_pin(state)
}

fn can_close_idle_pin(state: &State) -> bool {
    if state.group_locked.get()
        || state.group_hidden.get()
        || !super::capture_input::exclusive_available(state)
        || super::group_lock::editing_busy(state)
        || state.copy_job.borrow().is_some()
        || state.export.borrow().is_some()
    {
        return false;
    }
    {
        let canvas = state.canvas.borrow();
        canvas.pinned
            && !canvas.crop_mode
            && !canvas.blocks_wheel()
            && canvas.drag.is_none()
            && canvas.scale_pending.is_none()
            && canvas.crop_pending.is_none()
    }
}

pub(super) unsafe fn opacity_wheel(hwnd: HWND, state: &State, wp: WPARAM) {
    let mut deltas = vec![(wp.0 >> 16) as i16];
    let proxy = preview::handle(state);
    for _ in 0..255 {
        let mut queued = MSG::default();
        if !PeekMessageW(&mut queued, None, 0, 0, PM_NOREMOVE).as_bool()
            || queued.message != WM_MOUSEWHEEL
            || (queued.hwnd != hwnd && Some(queued.hwnd) != proxy)
            || queued.wParam.0 as u16 != wp.0 as u16
            || !state.lifetime.owns(hwnd)
        {
            break;
        }
        let destination = queued.hwnd;
        if !PeekMessageW(
            &mut queued,
            Some(destination),
            WM_MOUSEWHEEL,
            WM_MOUSEWHEEL,
            PM_REMOVE,
        )
        .as_bool()
        {
            break;
        }
        deltas.push((queued.wParam.0 >> 16) as i16);
    }
    if stationary::active(state) {
        animation::stop(hwnd, state);
    }
    let locked = state.opacity_floor_locked.get();
    let changed = {
        let mut canvas = state.canvas.borrow_mut();
        // Ordinary and minimized views save opacity separately; minimized adjustments must not overwrite the expansion restore value.
        let opacity = if canvas.minified.is_some() {
            &mut canvas.minified_opacity
        } else {
            &mut canvas.normal_opacity
        };
        let initial = *opacity;
        let mut current = initial;
        for delta in deltas {
            let floor = if locked && delta < 0 {
                current.min(0.05)
            } else {
                0.0
            };
            current = (current + f32::from(delta) * 0.001).clamp(floor, 1.0);
        }
        *opacity = current;
        canvas.window_opacity = current;
        current != initial
    };
    if changed {
        animation::defer_opacity_sidebar(hwnd, state);
        // Reuse WM_PAINT's GPU/CPU opacity commit; never hold a Canvas borrow across Win32 calls.
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub unsafe fn fit(hwnd: HWND, state: &State) {
    let mut rect = RECT::default();
    if GetClientRect(hwnd, &mut rect).is_err() {
        return;
    }
    fit_size(
        hwnd,
        state,
        (rect.right - rect.left, rect.bottom - rect.top),
    );
}

unsafe fn fit_size(hwnd: HWND, state: &State, size: (i32, i32)) {
    if let Some(viewport) = fitted_viewport(hwnd, state, size) {
        state.canvas.borrow_mut().viewport = viewport;
    }
}

pub(super) unsafe fn fitted_viewport(
    hwnd: HWND,
    state: &State,
    size: (i32, i32),
) -> Option<crate::viewport::Viewport> {
    let canvas = state.canvas.borrow();
    let display = state.resolved_display.borrow();
    let image = display
        .as_ref()
        .map(|frame| &frame.image)
        .or(canvas.image.as_ref());
    if let Some(image) = image {
        let dpi = GetDpiForWindow(hwnd).max(1) as f32;
        let crop = display.as_ref().map_or_else(
            || canvas.editor.annotation_frame(),
            |frame| {
                frame
                    .editor
                    .as_deref()
                    .and_then(|editor| editor.annotation_frame())
            },
        );
        let (x, y, width, height) = crop
            .map_or((0.0, 0.0, image.width as f32, image.height as f32), |r| {
                (r.x as f32, r.y as f32, r.width as f32, r.height as f32)
            });
        return Some(fit_frame(
            (size.0 as f32, size.1 as f32),
            (x, y, width, height),
            dpi,
        ));
    }
    None
}

fn fit_frame(
    client: (f32, f32),
    frame: (f32, f32, f32, f32),
    dpi: f32,
) -> crate::viewport::Viewport {
    let (x, y, width, height) = frame;
    let scale = ((client.0 / width).min(client.1 / height) * 96.0 / dpi).max(0.0001);
    // The client area uses physical pixels and the viewport logical pixels; split padding evenly before offsetting the crop origin.
    let logical = (client.0 * 96.0 / dpi, client.1 * 96.0 / dpi);
    crate::viewport::Viewport {
        scale,
        origin: Point {
            x: (logical.0 - width * scale) * 0.5 - x * scale,
            y: (logical.1 - height * scale) * 0.5 - y * scale,
        },
    }
}

#[cfg(test)]
#[path = "pin_escape_tests.rs"]
mod escape_tests;

#[cfg(test)]
#[path = "pin_wheel_tests.rs"]
mod wheel_tests;

#[cfg(test)]
#[path = "pin_zoom_tests.rs"]
mod zoom_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fitted_content_centers_horizontal_and_vertical_letterboxing_at_each_dpi() {
        for dpi in [96.0, 120.0, 144.0, 192.0] {
            for (client, expected) in [
                ((200.0, 100.0), (50.0, 0.0, 150.0, 100.0)),
                ((100.0, 200.0), (0.0, 50.0, 100.0, 150.0)),
                ((100.0, 100.0), (0.0, 0.0, 100.0, 100.0)),
            ] {
                assert_frame(client, (0.0, 0.0, 100.0, 100.0), dpi, expected);
            }
        }
    }
    #[test]
    fn cropped_fractional_and_non_square_frames_center_without_changing_mapping() {
        for dpi in [96.0, 120.0, 144.0, 192.0] {
            assert_frame(
                (200.0, 200.0),
                (12.5, 7.25, 100.0, 50.0),
                dpi,
                (0.0, 50.0, 200.0, 150.0),
            );
            assert_frame(
                (200.0, 100.0),
                (1.25, 0.5, 3.25, 3.25),
                dpi,
                (50.0, 0.0, 150.0, 100.0),
            );
        }
    }
    fn assert_frame(
        client: (f32, f32),
        frame: (f32, f32, f32, f32),
        dpi: f32,
        expected: (f32, f32, f32, f32),
    ) {
        let view = fit_frame(client, frame, dpi);
        let factor = dpi / 96.0;
        let (x, y, width, height) = frame;
        for (actual, expected) in [
            ((view.origin.x + x * view.scale) * factor, expected.0),
            ((view.origin.y + y * view.scale) * factor, expected.1),
            (
                (view.origin.x + (x + width) * view.scale) * factor,
                expected.2,
            ),
            (
                (view.origin.y + (y + height) * view.scale) * factor,
                expected.3,
            ),
        ] {
            assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
        }
        let center = view.image_point(Point {
            x: client.0 / factor * 0.5,
            y: client.1 / factor * 0.5,
        });
        assert!((center.x - x - width * 0.5).abs() < 0.001);
        assert!((center.y - y - height * 0.5).abs() < 0.001);
    }
    #[test]
    fn fractional_frame_fits_physical_client_without_using_ceil_buffer_extent() {
        for dpi in [96.0, 144.0, 192.0] {
            for (x, y) in [(0.0, 0.0), (1.25, 0.5)] {
                let view = fit_frame((725.0, 325.0), (x, y, 7.25, 3.25), dpi);
                let factor = dpi / 96.0;
                assert!(((view.origin.x + x * view.scale) * factor).abs() < 0.001);
                assert!(((view.origin.y + y * view.scale) * factor).abs() < 0.001);
                assert!(((view.origin.x + (x + 7.25) * view.scale) * factor - 725.0).abs() < 0.001);
                assert!(((view.origin.y + (y + 3.25) * view.scale) * factor - 325.0).abs() < 0.001);
            }
        }
    }
}
