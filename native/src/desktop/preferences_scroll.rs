//! One bounded wheel animation per preferences window. Accumulate sub-pixel
//! deltas (precision wheels) and advance to the most recent target, not a queue.
use super::{
    preferences_geometry::compute_layout, preferences_layout::Page, preferences_theme::px,
    preferences_window::WindowHost,
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::InvalidateRect,
    UI::WindowsAndMessaging::{GetClientRect, KillTimer, SetTimer},
};

pub(super) const TIMER: usize = 0x532;

#[derive(Default)]
pub(super) struct Wheel {
    target: Option<i32>,
    remainder: i64,
}

impl Wheel {
    fn feed(&mut self, pos: i32, delta: i32, dpi: u32, max: i32) {
        let distance = self.remainder - i64::from(delta) * i64::from(px(dpi, 38));
        let base = i64::from(self.target.unwrap_or(pos));
        let units = (base * 120 + distance).clamp(0, i64::from(max) * 120);
        let next = base + (units - base * 120) / 120;
        self.remainder = units - next * 120;
        self.target = (next != i64::from(pos)).then_some(next as i32);
    }

    fn step(&mut self, pos: i32) -> Option<i32> {
        let end = self.target?;
        let next = end - (end - pos) / 2;
        if next == end {
            self.target = None;
        }
        Some(next)
    }
}

impl WindowHost {
    pub(super) unsafe fn stop_scroll(&mut self, hwnd: HWND) {
        if self.wheel.target.is_some() {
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
        let running = self.wheel.target.is_some();
        self.wheel.feed(self.state.scroll, delta, self.dpi, max);
        if self.wheel.target.is_none() {
            if running {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
        } else if !running {
            self.scroll_tick(hwnd);
            if self.wheel.target.is_some() && SetTimer(Some(hwnd), TIMER, 15, None) == 0 {
                // Timer exhaustion must not make the end of the page unreachable.
                if let Some(end) = self.wheel.target.take() {
                    self.move_viewport(hwnd, end);
                }
            }
        }
        true
    }

    pub(super) unsafe fn scroll_tick(&mut self, hwnd: HWND) {
        if let Some(next) = self.wheel.step(self.state.scroll) {
            if self.wheel.target.is_none() {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(wheel: &mut Wheel, mut pos: i32) -> i32 {
        for _ in 0..32 {
            let Some(next) = wheel.step(pos) else {
                return pos;
            };
            assert_ne!(next, pos);
            pos = next;
        }
        panic!("wheel must settle without a perpetual timer");
    }

    #[test]
    fn wheel_accumulates_precision_deltas_and_reverses_before_settling() {
        for dpi in [96, 120, 144, 192] {
            let mut wheel = Wheel::default();
            for _ in 0..120 {
                wheel.feed(0, -1, dpi, 500);
            }
            let first = wheel.step(0).unwrap();
            assert!((1..px(dpi, 38)).contains(&first));
            assert_eq!(settle(&mut wheel, first), px(dpi, 38));
            wheel.feed(0, -240, dpi, 500);
            let pos = wheel.step(0).unwrap();
            wheel.feed(pos, 120, dpi, 500);
            assert_eq!(settle(&mut wheel, pos), px(dpi, 38));
            wheel.feed(0, i16::MIN.into(), dpi, 49);
            assert_eq!(settle(&mut wheel, 0), 49);
            wheel.feed(49, i16::MAX.into(), dpi, 49);
            assert_eq!(settle(&mut wheel, 49), 0);
            assert_eq!(wheel.remainder, 0);
        }
    }
}
