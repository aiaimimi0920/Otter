//! One bounded wheel animation per preferences window. Accumulate sub-pixel
//! deltas (precision wheels) and advance to the most recent target, not a queue.
use super::{
    preferences_geometry::compute_layout, preferences_layout::Page, preferences_window::WindowHost,
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::InvalidateRect,
    UI::WindowsAndMessaging::{GetClientRect, KillTimer, SetTimer},
};

pub(super) const TIMER: usize = 0x532;

pub(super) use otter_core::preferences_model::Wheel;

impl WindowHost {
    pub(super) unsafe fn stop_scroll(&mut self, hwnd: HWND) {
        if self.wheel.running() {
            let _ = KillTimer(Some(hwnd), TIMER);
        }
        self.wheel = Wheel::default();
    }

    pub(super) unsafe fn wheel_input(&mut self, hwnd: HWND, delta: i32) -> bool {
        if self.state.thumb_drag.is_some() || self.state.open_select.is_some() {
            return true;
        }
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return false;
        }
        let Some((_, _, max)) = compute_layout(&self.state, client, self.dpi).scroll_thumb else {
            return false;
        };
        let running = self.wheel.running();
        self.wheel.feed(self.state.scroll, delta, self.dpi, max);
        if !self.wheel.running() {
            if running {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
        } else if !running {
            self.scroll_tick(hwnd);
            if self.wheel.running() && SetTimer(Some(hwnd), TIMER, 15, None) == 0 {
                // Timer exhaustion must not make the end of the page unreachable.
                if let Some(end) = self.wheel.finish() {
                    self.move_viewport(hwnd, end);
                }
            }
        }
        true
    }

    pub(super) unsafe fn scroll_tick(&mut self, hwnd: HWND) {
        if let Some(next) = self.wheel.step(self.state.scroll) {
            if !self.wheel.running() {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
            self.move_viewport(hwnd, next);
        }
    }

    unsafe fn move_viewport(&mut self, hwnd: HWND, pos: i32) {
        self.state.scroll = pos;
        self.state.hover = None;
        if matches!(self.state.page, Page::Naming | Page::General) {
            self.sync_edits(hwnd);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
