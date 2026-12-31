//! Synchronize committed source-crop bounds to physical pin windows; release Canvas borrows before Win32 calls.
use super::State;
use crate::{crop_geometry::Rect, pin_geometry::PinRect};
use std::{collections::VecDeque, sync::Weak};
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, RECT};
#[cfg(test)]
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindowVisible, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER, WM_WINDOWPOSCHANGED,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_KEYDOWN};

#[derive(Clone, Copy)]
enum SyncMode {
    Auto,
    Reframe(i32, i32),
    Rotate90,
}

/// Weak pixel identities cannot retain undone images; 64 slots cover the bounded 50-step document history.
#[derive(Default)]
pub(super) struct History {
    frames: VecDeque<(Weak<crate::pixels::Storage>, Rect, PinRect)>,
    applied: Option<PinRect>,
}

impl History {
    fn remember(&mut self, pixels: &crate::pixels::Pixels, frame: Rect, window: PinRect) {
        let key = pixels.downgrade();
        self.frames
            .retain(|(p, r, _)| p.strong_count() > 0 && !(p.ptr_eq(&key) && *r == frame));
        self.frames.push_back((key, frame, window));
        if self.frames.len() > 64 {
            self.frames.pop_front();
        }
    }
    fn restored(&self, pixels: &crate::pixels::Pixels, frame: Rect) -> Option<PinRect> {
        let key = pixels.downgrade();
        self.frames
            .iter()
            .find(|(p, r, _)| p.ptr_eq(&key) && *r == frame)
            .map(|(_, _, w)| *w)
    }
}

/// Work-area-relative placement includes negative monitors; no side slot means no overlapping fallback popup.
pub(crate) fn preview_placement(
    pin: RECT,
    work: RECT,
    size: (u32, u32),
    scale: f64,
    dpi: u32,
) -> Option<RECT> {
    if size.0 == 0
        || size.1 == 0
        || !scale.is_finite()
        || scale <= 0.0
        || work.right <= work.left
        || work.bottom <= work.top
        || pin.right <= work.left
        || pin.left >= work.right
        || pin.bottom <= work.top
        || pin.top >= work.bottom
    {
        return None;
    }
    let px = |dip: i32| {
        ((i64::from(dip) * i64::from(dpi.max(96)) + 48) / 96).min(i64::from(i32::MAX)) as i32
    };
    let (gap, min_side) = (px(12), px(96));
    let right = work
        .right
        .saturating_sub(pin.right)
        .saturating_sub(gap.saturating_mul(2));
    let left = pin
        .left
        .saturating_sub(work.left)
        .saturating_sub(gap.saturating_mul(2));
    let use_right = right >= min_side || right >= left;
    let side = if use_right { right } else { left };
    let height =
        (i64::from(work.bottom) - i64::from(work.top) - i64::from(gap) * 2).clamp(0, 1120) as i32;
    if side <= 0 || height <= 0 {
        return None;
    }
    let (rw, rh) = (size.0 as f64, size.1 as f64);
    let scale = scale
        .min(side.min(px(360)).min(720) as f64 / rw)
        .min(height.min(px(560)) as f64 / rh);
    let (w, h) = (
        (rw * scale).round().max(1.0) as i32,
        (rh * scale).round().max(1.0) as i32,
    );
    let x = if use_right {
        pin.right.checked_add(gap)?
    } else {
        pin.left.checked_sub(gap)?.checked_sub(w)?
    };
    let lo = work.top.checked_add(gap)?;
    let hi = work.bottom.checked_sub(gap)?.checked_sub(h)?.max(lo);
    let y = pin.top.clamp(lo, hi);
    Some(RECT {
        left: x,
        top: y,
        right: x.checked_add(w)?,
        bottom: y.checked_add(h)?,
    })
}

fn placement(window: PinRect, old: Rect, new: Rect, scale: f64) -> Option<PinRect> {
    if !scale.is_finite()
        || scale <= 0.0
        || !new.width.is_finite()
        || !new.height.is_finite()
        || new.width <= 0.0
        || new.height <= 0.0
    {
        return None;
    }
    // Restoring the full source may exceed swap-chain budgets at current zoom; reduce display scale if needed.
    let scale = scale
        .min(8192.0 / new.width.max(new.height))
        .min((16_777_216.0 / (new.width * new.height)).sqrt());
    let width = (new.width * scale).floor().max(1.0) as u32;
    let height = (new.height * scale).floor().max(1.0) as u32;
    let x = window.x as f64 + (new.x - old.x) * scale;
    let y = window.y as f64 + (new.y - old.y) * scale;
    if !x.is_finite()
        || !y.is_finite()
        || x < i32::MIN as f64
        || y < i32::MIN as f64
        || x + width as f64 > i32::MAX as f64
        || y + height as f64 > i32::MAX as f64
    {
        return None;
    }
    Some(PinRect {
        x: x.round() as i32,
        y: y.round() as i32,
        width,
        height,
    })
}

/// Swap window dimensions around its screen center `(cx, cy)` under swapchain limits and monitor `work` bounds.
pub(crate) fn rotate_window_placement(
    window: PinRect,
    new_size: (u32, u32),
    scale: f64,
    work: RECT,
) -> Option<PinRect> {
    let (nw, nh) = (f64::from(new_size.0), f64::from(new_size.1));
    if !scale.is_finite() || scale <= 0.0 || nw <= 0.0 || nh <= 0.0 {
        return None;
    }
    let scale = scale
        .min(8192.0 / nw.max(nh))
        .min((16_777_216.0 / (nw * nh)).sqrt());
    let width = (nw * scale + 1e-9).floor().max(1.0) as u32;
    let height = (nh * scale + 1e-9).floor().max(1.0) as u32;
    let cx2 = i64::from(window.x) * 2 + i64::from(window.width);
    let cy2 = i64::from(window.y) * 2 + i64::from(window.height);
    let mut x = ((cx2 - i64::from(width)) / 2) as i32;
    let mut y = ((cy2 - i64::from(height)) / 2) as i32;
    if work.right > work.left && work.bottom > work.top {
        let (ww, wh) = (width as i32, height as i32);
        if window.x + window.width as i32 <= work.right && x + ww > work.right {
            x = (work.right - ww).max(work.left);
        }
        if window.x >= work.left && x < work.left {
            x = work.left;
        }
        if window.y + window.height as i32 <= work.bottom && y + wh > work.bottom {
            y = (work.bottom - wh).max(work.top);
        }
        if window.y >= work.top && y < work.top {
            y = work.top;
        }
        let vis_x = 48.min(ww).min(work.right - work.left);
        let vis_y = 48.min(wh).min(work.bottom - work.top);
        x = x.clamp(
            (work.left + vis_x - ww).min(work.right - vis_x),
            work.right - vis_x,
        );
        y = y.clamp(
            (work.top + vis_y - wh).min(work.bottom - vis_y),
            work.bottom - vis_y,
        );
    }
    Some(PinRect {
        x,
        y,
        width,
        height,
    })
}

unsafe fn monitor_work_rect(hwnd: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    if GetMonitorInfoW(mon, &mut info).as_bool() {
        info.rcWork
    } else {
        RECT::default()
    }
}

pub(super) unsafe fn sync(hwnd: HWND, state: &State) -> Result<()> {
    sync_with(hwnd, state, SyncMode::Auto)
}

pub(super) unsafe fn sync_reframed(hwnd: HWND, state: &State, delta: (i32, i32)) -> Result<()> {
    sync_with(hwnd, state, SyncMode::Reframe(delta.0, delta.1))
}

pub(super) unsafe fn sync_rotated(hwnd: HWND, state: &State) -> Result<()> {
    sync_with(hwnd, state, SyncMode::Rotate90)
}

unsafe fn sync_with(hwnd: HWND, state: &State, mut mode: SyncMode) -> Result<()> {
    let prepared = {
        let mut canvas = state.canvas.borrow_mut();
        let pending_delta = canvas.crop_reframe_delta.take();
        if let (SyncMode::Auto, Some((dx, dy))) = (mode, pending_delta) {
            mode = SyncMode::Reframe(dx, dy);
        }
        if !canvas.pinned {
            return Ok(());
        }
        let Some(image) = &canvas.image else {
            return Ok(());
        };
        let img_size = (image.width, image.height);
        let pixels = image.pixels.clone();
        let full = Rect {
            x: 0.0,
            y: 0.0,
            width: image.width as f64,
            height: image.height as f64,
        };
        let new_crop = canvas.editor.annotation_frame();
        let new_vis = new_crop.unwrap_or(full);
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect)?;
        let window = PinRect {
            x: rect.left,
            y: rect.top,
            width: (rect.right - rect.left).max(1) as u32,
            height: (rect.bottom - rect.top).max(1) as u32,
        };
        // A manual move/zoom starts a fresh placement epoch rather than restoring stale screen positions.
        if canvas
            .crop_geometry
            .applied
            .is_some_and(|last| last != window)
        {
            canvas.crop_geometry = History::default();
        }
        let scale = canvas.viewport.scale as f64 * GetDpiForWindow(hwnd).max(1) as f64 / 96.0;
        let next = match mode {
            SyncMode::Rotate90 => {
                if let Some((old_pixels, _, old_frame)) = canvas.applied_base.clone() {
                    canvas
                        .crop_geometry
                        .remember(&old_pixels, old_frame, window);
                }
                rotate_window_placement(window, img_size, scale, monitor_work_rect(hwnd))
            }
            SyncMode::Reframe(left, top) => {
                let prev_vis = canvas
                    .applied_base
                    .as_ref()
                    .map_or(full, |(_, _, vis)| *vis);
                if let Some((old_pixels, _, old_frame)) = canvas.applied_base.clone() {
                    canvas
                        .crop_geometry
                        .remember(&old_pixels, old_frame, window);
                }
                let old_r = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: prev_vis.width,
                    height: prev_vis.height,
                };
                let new_r = Rect {
                    x: f64::from(left),
                    y: f64::from(top),
                    width: new_vis.width,
                    height: new_vis.height,
                };
                placement(window, old_r, new_r, scale)
            }
            SyncMode::Auto => {
                let (restored, (old_rect, new_rect)) = match &canvas.applied_base {
                    Some((prev_pixels, prev_size, prev_vis)) => {
                        let size_changed = *prev_size != img_size;
                        let crop_changed = new_crop != canvas.applied_crop;
                        let px_changed = !prev_pixels.same_storage(&pixels);
                        let hit = px_changed
                            .then(|| canvas.crop_geometry.restored(&pixels, new_vis))
                            .flatten();
                        if !size_changed && !crop_changed && hit.is_none() {
                            if px_changed {
                                canvas.record_applied_frame();
                            }
                            return Ok(());
                        }
                        let vis_changed = (prev_vis.width - new_vis.width).abs() > 1e-6
                            || (prev_vis.height - new_vis.height).abs() > 1e-6;
                        let pair = if size_changed || (px_changed && vis_changed) {
                            (
                                Rect {
                                    x: 0.0,
                                    y: 0.0,
                                    width: prev_vis.width,
                                    height: prev_vis.height,
                                },
                                Rect {
                                    x: 0.0,
                                    y: 0.0,
                                    width: new_vis.width,
                                    height: new_vis.height,
                                },
                            )
                        } else {
                            (canvas.applied_crop.unwrap_or(full), new_vis)
                        };
                        (hit, pair)
                    }
                    None => {
                        if new_crop == canvas.applied_crop {
                            canvas.record_applied_frame();
                            return Ok(());
                        }
                        (
                            canvas.crop_geometry.restored(&pixels, new_vis),
                            (canvas.applied_crop.unwrap_or(full), new_vis),
                        )
                    }
                };
                if let Some((old_pixels, _, old_frame)) = canvas.applied_base.clone() {
                    canvas
                        .crop_geometry
                        .remember(&old_pixels, old_frame, window);
                }
                restored.or_else(|| placement(window, old_rect, new_rect, scale))
            }
        }
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid cropped window placement"))?;
        next
    };
    let can_atomic = state.lifetime.owns(hwnd)
        && !state.render_active.get()
        && state.pin_resize.rect.get().is_none();
    if can_atomic {
        let use_proxy =
            IsWindowVisible(hwnd).as_bool() && !state.canvas.borrow().software_selected();
        let proxied = if use_proxy {
            let vp = super::pin_window::fitted_viewport(
                hwnd,
                state,
                (prepared.width as i32, prepared.height as i32),
            );
            let ok =
                super::pin_window::preview::begin_with_viewport(hwnd, state, prepared, vp).is_ok();
            if ok {
                super::crop_input::preview::hide(state);
            }
            ok
        } else {
            false
        };
        if super::pin_window::presentation::apply(hwnd, state, prepared) {
            {
                let mut canvas = state.canvas.borrow_mut();
                canvas.record_applied_frame();
                canvas.crop_geometry.applied = Some(prepared);
            }
            super::tool_panel::follow(hwnd, state, WM_WINDOWPOSCHANGED);
            super::device_authorization_ui::share::follow(hwnd, state);
            if proxied {
                super::pin_window::animation::stop(hwnd, state);
            }
            return Ok(());
        }
        if proxied {
            super::pin_window::animation::stop(hwnd, state);
        }
    }
    SetWindowPos(
        hwnd,
        None,
        prepared.x,
        prepared.y,
        prepared.width as i32,
        prepared.height as i32,
        SWP_NOZORDER | SWP_NOACTIVATE,
    )?;
    {
        let mut canvas = state.canvas.borrow_mut();
        canvas.record_applied_frame();
        canvas.crop_geometry.applied = Some(prepared);
    }
    super::pin_window::fit(hwnd, state);
    super::hit_region::update(hwnd, state)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "crop_window_tests.rs"]
mod tests;
