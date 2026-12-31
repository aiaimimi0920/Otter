//! Frozen-frame Win32 input. The host owns the HWND, pixels, loupe and clipboard.
use crate::{capture_selector_input as capture_selection, capture_windows};
use std::cell::Cell;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::InvalidateRect,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Quick,
    Adjust,
    Live,
}

pub struct Controller {
    width: u32,
    height: u32,
    model: Cell<capture_selection::Selection>,
    pointer: Cell<Option<POINT>>,
    done: Cell<bool>,
    accepted: Cell<bool>,
    windows: Vec<RECT>,
    hover: Cell<Option<RECT>>,
    mode: Mode,
    whole_window: Cell<bool>,
    press: Cell<Option<POINT>>,
}
impl Controller {
    pub fn new(width: u32, height: u32, windows: Vec<RECT>, mode: Mode) -> Self {
        Self {
            width,
            height,
            windows,
            hover: Cell::new(None),
            pointer: Cell::new(None),
            model: Cell::new(capture_selection::Selection::new(width, height)),
            done: Cell::new(false),
            accepted: Cell::new(false),
            mode,
            whole_window: Cell::new(false),
            press: Cell::new(None),
        }
    }
    pub fn prime(&self, initialize: impl FnOnce(&Cell<Option<POINT>>)) {
        initialize(&self.pointer);
        self.hover.set(
            self.pointer
                .get()
                .and_then(|p| capture_windows::pick(&self.windows, p)),
        );
    }
    pub fn pointer(&self) -> Option<POINT> {
        self.pointer.get()
    }
    pub fn model(&self) -> capture_selection::Selection {
        self.model.get()
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn done(&self) -> bool {
        self.done.get()
    }
    pub fn stop(&self) {
        self.done.set(true);
    }
    pub fn result(&self) -> Option<(RECT, bool)> {
        if !self.accepted.get() {
            return None;
        }
        self.model
            .get()
            .rect
            .map(|rect| (rect, self.whole_window.get()))
    }
    pub fn preview_rect(&self) -> Option<RECT> {
        let model = self.model.get();
        model.rect.or_else(|| {
            if model.is_dragging() {
                None
            } else {
                self.hover.get()
            }
        })
    }
    /// # Safety
    /// Called on the owning window thread after a successful clipboard write.
    pub unsafe fn copied(&self, hwnd: HWND) {
        let mut model = self.model.get();
        model.cancel_drag();
        self.model.set(model);
        self.press.set(None);
        self.done.set(true);
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
    /// Returns false for host actions (including copy, paint and default processing).
    /// # Safety
    /// Dispatch on the selector thread with its live HWND. SetCapture and
    /// ReleaseCapture may synchronously reenter; never hold an exclusive borrow.
    pub unsafe fn dispatch(
        &self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        // Keep the message switch in this crate, not monomorphized into each host.
        schedule: &dyn Fn(),
    ) -> bool {
        // Freeze the result after release submission so reentrant input during capture release/window destruction cannot rewrite selection.
        if self.done.get()
            && matches!(
                message,
                WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_KEYDOWN
            )
        {
            return true;
        }
        let point = || POINT {
            x: lparam.0 as i16 as i32,
            y: (lparam.0 >> 16) as i16 as i32,
        };
        let mut model = self.model.get();
        if !self.done.get()
            && capture_selection::modifier(&mut model, message, wparam, self.pointer.get())
        {
            self.model.set(model);
            let _ = InvalidateRect(Some(hwnd), None, false);
            return true;
        }
        match message {
            WM_LBUTTONDOWN => {
                self.press.set(Some(point()));
                self.pointer.set(Some(point()));
                self.hover
                    .set(capture_windows::pick(&self.windows, point()));
                let mut model = self.model.get();
                if self.mode == Mode::Quick {
                    model = capture_selection::Selection::new(self.width, self.height);
                }
                model.begin(
                    point(),
                    (6 * windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) / 96) as i32,
                );
                self.model.set(model);
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_MOUSEMOVE => {
                let next = point();
                if self.pointer.replace(Some(next)) == Some(next) {
                    return true;
                }
                let before = self.preview_rect();
                let hover = capture_windows::pick(&self.windows, next);
                self.hover.set(hover);
                if GetCapture() == hwnd {
                    let mut model = self.model.get();
                    capture_selection::mouse(&mut model, next, wparam);
                    self.model.set(model);
                }
                let after = self.preview_rect();
                schedule();
                invalidate_changed_preview(hwnd, before, after);
            }
            WM_LBUTTONUP if GetCapture() == hwnd => {
                self.pointer.set(Some(point()));
                let mut model = self.model.get();
                capture_selection::mouse(&mut model, point(), wparam);
                model.release();
                let press = self.press.take();
                let dragged = model.rect.is_some() && press.is_some_and(|start| start != point());
                if model.rect.is_none() && (self.mode != Mode::Quick || press == Some(point())) {
                    model.rect = self.hover.get();
                }
                self.model.set(model);
                if (self.mode == Mode::Quick && model.rect.is_some())
                    || (self.mode == Mode::Live && dragged)
                {
                    self.accepted.set(true);
                    self.done.set(true);
                }
                let _ = ReleaseCapture();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_LBUTTONDBLCLK if self.mode == Mode::Live => {
                // Select the hovered window in current Z order on the same selection surface; revalidate identity/bounds after leaving the message loop.
                if let Some(rect) = capture_windows::pick(&self.windows, point()) {
                    let mut model = self.model.get();
                    model.cancel_drag();
                    model.rect = Some(rect);
                    self.model.set(model);
                    self.whole_window.set(true);
                    self.accepted.set(true);
                    self.done.set(true);
                }
            }
            WM_KEYDOWN if wparam.0 == VK_RETURN.0 as usize && self.mode != Mode::Quick => {
                if self.preview_rect().is_some() && !self.model.get().is_dragging() {
                    let mut model = self.model.get();
                    model.rect = self.preview_rect();
                    self.model.set(model);
                    self.accepted.set(true);
                    self.done.set(true);
                }
            }
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => self.done.set(true),
            WM_KEYDOWN
                if self.mode != Mode::Quick
                    && (VK_LEFT.0 as usize..=VK_DOWN.0 as usize).contains(&wparam.0) =>
            {
                let step = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                    10
                } else {
                    1
                };
                let (dx, dy) = match wparam.0 as u16 {
                    0x25 => (-step, 0),
                    0x26 => (0, -step),
                    0x27 => (step, 0),
                    _ => (0, step),
                };
                let mut model = self.model.get();
                let before = model.rect;
                model.nudge(dx, dy);
                self.model.set(model);
                invalidate_changed_preview(hwnd, before, model.rect);
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                let mut model = self.model.get();
                model.cancel_drag();
                self.model.set(model);
                if message == WM_CANCELMODE && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_RBUTTONDOWN | WM_CLOSE | WM_DESTROY | WM_DISPLAYCHANGE => self.done.set(true),
            _ => return false,
        }
        true
    }
}

// Avoid a DPI query and a frozen-frame redraw on clamped drags and nudges.
unsafe fn invalidate_changed_preview(hwnd: HWND, before: Option<RECT>, after: Option<RECT>) {
    if before != after {
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).clamp(96, 768);
        invalidate_selection_change(hwnd, before, after, dpi);
    }
}

fn decoration_bounds(rect: RECT, dpi: u32) -> RECT {
    let scale = |value: i32| (value * dpi as i32 + 48) / 96;
    let pad = scale(6);
    RECT {
        left: rect.left.saturating_sub(scale(640)),
        top: rect.top.saturating_sub(scale(32)),
        right: rect
            .right
            .saturating_add(pad)
            .max(rect.left.saturating_add(scale(640))),
        bottom: rect.bottom.saturating_add(scale(32)),
    }
}

/// # Safety
/// The window must be a live selection or outline window on this thread.
pub unsafe fn invalidate_selection_change(
    hwnd: HWND,
    before: Option<RECT>,
    after: Option<RECT>,
    dpi: u32,
) {
    match (
        before.map(|r| decoration_bounds(r, dpi)),
        after.map(|r| decoration_bounds(r, dpi)),
    ) {
        (Some(a), Some(b)) => {
            let _ = InvalidateRect(Some(hwnd), Some(&a), false);
            let _ = InvalidateRect(Some(hwnd), Some(&b), false);
        }
        (Some(r), None) | (None, Some(r)) => {
            let _ = InvalidateRect(Some(hwnd), Some(&r), false);
        }
        (None, None) => {}
    }
}

#[cfg(test)]
#[path = "capture_frozen_tests.rs"]
mod tests;
