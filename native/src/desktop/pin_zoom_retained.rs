//! A parked ULW bitmap is owned by the window manager. Keep evidence, not a second 4K bitmap.
use super::*;
use std::sync::Weak;

#[derive(PartialEq)]
struct Inputs {
    rect: PinRect,
    dpi: u32,
    viewport: crate::viewport::Viewport,
    pixel: otter_core::pin_pixel_view::PixelViewConfig,
    opacity: f32,
    border: bool,
    accent: crate::desktop::pin_border_style::Accent,
    size: (u32, u32),
    locked: bool,
    epoch: u64,
}

pub(super) struct Frame {
    inputs: Inputs,
    pixels: Weak<otter_core::pixels::Storage>,
}

impl Frame {
    unsafe fn capture(hwnd: HWND, state: &State, p: &Preview, rect: PinRect) -> Option<Self> {
        use crate::desktop::{application::chrome, display_snapshot, pin_window::stationary};
        if !stationary::active(state)
            || !display_snapshot::static_pin_ready(state)
            || state.anim_pin.borrow().is_some()
            || state.group_hidden.get()
            || state.pin_resize.rect.get().is_some()
            || !state.lifetime.owns(hwnd)
            || p.quarantined.get()
            || !p.window.shared()
        {
            return None;
        }
        let c = state.canvas.borrow();
        let image = c.image.as_ref()?;
        // Stamp covers the document, frame style, opacity and ruler revisions. Exclude
        // dynamic/interactive layers rather than guessing whether a repaint is needed.
        if c.tool != crate::editor::Tool::Pan
            || c.selected.is_some()
            || c.multi_selection.is_some()
            || c.translation.is_some()
            || c.extension_views.is_some()
            || c.ruler.enabled
            || c.pixel_view.show_grid
            || c.palette_spotlight.is_some()
            || c.crop_mode
            || c.editor.draft().is_some()
            || crate::desktop::translation_gesture::can_interact(state)
        {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            return None;
        }
        Some(Self {
            inputs: Inputs {
                rect,
                dpi,
                viewport: c.viewport,
                pixel: c.pixel_view,
                opacity: c.window_opacity,
                border: chrome::border_visible(&state.chrome, hwnd),
                accent: crate::desktop::tool_panel::strip::focus::accent(hwnd),
                size: (image.width, image.height),
                locked: state.pin_locked.get(),
                epoch: p.epoch.get(),
            },
            pixels: image.pixels.downgrade(),
        })
    }
}

// Only skip an ordinary paint. Forced refresh, recovery and all uncertain window
// states go through prepare(), including its affinity and Z-order synchronization.
pub(in crate::desktop) unsafe fn reuse(hwnd: HWND, state: &State) -> bool {
    let Some(p) = state.pin_animation.preview.borrow().clone() else {
        return false;
    };
    if state.error.borrow().is_some()
        || !fresh(state)
        || p.canvas.borrow().is_some()
        || !IsWindowVisible(hwnd).as_bool()
        || IsIconic(hwnd).as_bool()
    {
        return false;
    }
    let ring = p.window.hwnd;
    let (mut owner_affinity, mut preview_affinity) = (0, 0);
    let (mut host, mut outer) = (RECT::default(), RECT::default());
    if !IsWindowVisible(ring).as_bool()
        || GetWindow(ring, GW_HWNDNEXT).ok() != Some(hwnd)
        || GetWindowDisplayAffinity(hwnd, &mut owner_affinity).is_err()
        || GetWindowDisplayAffinity(ring, &mut preview_affinity).is_err()
        || owner_affinity != preview_affinity
        || GetWindowRect(hwnd, &mut host).is_err()
        || GetWindowRect(ring, &mut outer).is_err()
    {
        return false;
    }
    let pad = p.padding.get() as i32;
    if outer.left != host.left - pad
        || outer.top != host.top - pad
        || outer.right != host.right + pad
        || outer.bottom != host.bottom + pad
        || host.right <= host.left
        || host.bottom <= host.top
    {
        return false;
    }
    let rect = PinRect {
        x: host.left,
        y: host.top,
        width: (host.right - host.left) as u32,
        height: (host.bottom - host.top) as u32,
    };
    let Some(now) = Frame::capture(hwnd, state, &p, rect) else {
        return false;
    };
    if !p
        .retained
        .borrow()
        .as_ref()
        .is_some_and(|last| last.inputs == now.inputs && last.pixels.ptr_eq(&now.pixels))
    {
        return false;
    }
    let region = CreateRectRgn(0, 0, 0, 0);
    if region.is_invalid() {
        return false;
    }
    let masked = GetWindowRgn(hwnd, region) == NULLREGION;
    let _ = DeleteObject(region.into());
    masked
}

pub(in crate::desktop::pin_window) unsafe fn refresh_snapshot(
    hwnd: HWND,
    state: &State,
    rect: PinRect,
) -> Result<()> {
    let preview = state.pin_animation.preview.borrow().clone();
    let Some(preview) = preview else {
        return Ok(());
    };
    preview.retained.take();
    let evidence = Frame::capture(hwnd, state, &preview, rect);
    let (canvas, stamp) = {
        let source = state.canvas.borrow();
        let frame = state.resolved_display.borrow();
        let canvas = source.zoom_snapshot(frame.as_ref())?.ok_or_else(|| {
            windows::core::Error::new(E_FAIL, "Stationary pin requires a complete document")
        })?;
        (canvas, Stamp::presentation(&source, frame.as_ref()))
    };
    let old = preview.canvas.replace(Some(canvas));
    if let Err(error) = preview.present(hwnd, state, rect) {
        preview.canvas.replace(old);
        return Err(error);
    }
    *preview.stamp.borrow_mut() = stamp;
    preview.locked.set(state.pin_locked.get());
    if super::super::stationary::active(state) {
        preview.canvas.borrow_mut().take();
        preview.retained.replace(evidence);
    }
    Ok(())
}
