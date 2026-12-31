//! Coalesce one burst on the owning UI thread. Never filter past another input
//! to find a wheel event, and never borrow the canvas while pumping messages.
use otter_core::pin_geometry::{PinRect, WheelZoom};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

const MAX_PACKETS: usize = 256;

pub struct WheelQueue<'a> {
    pub hwnd: HWND,
    pub proxy: Option<HWND>,
    pub owns: &'a dyn Fn() -> bool,
}

impl WheelQueue<'_> {
    /// # Safety
    /// The caller owns the queue and both windows. Only the host's private
    /// geometry acknowledgement may be dispatched between zoom packets.
    pub unsafe fn zoom(
        &self,
        zoom: &mut WheelZoom,
        current: PinRect,
        wp: WPARAM,
        lp: LPARAM,
        geometry_ack: u32,
    ) -> Option<PinRect> {
        let mut target = zoom.next(current, pointer(lp), steps(wp))?;
        self.drain(wp, Some(geometry_ack), |msg| {
            if let Some(next) = zoom.next(target, pointer(msg.lParam), steps(msg.wParam)) {
                target = next;
            }
        });
        (self.owns)().then_some(target)
    }

    /// # Safety
    /// The caller owns the queue and both windows. Opacity never consumes
    /// geometry acknowledgements; each packet is clamped independently.
    pub unsafe fn opacity(&self, wp: WPARAM) -> Option<OpacityBurst> {
        let mut burst = OpacityBurst {
            deltas: [0; MAX_PACKETS],
            len: 1,
        };
        burst.deltas[0] = (wp.0 >> 16) as i16;
        self.drain(wp, None, |msg| {
            burst.deltas[burst.len] = (msg.wParam.0 >> 16) as i16;
            burst.len += 1;
        });
        (self.owns)().then_some(burst)
    }

    unsafe fn drain(&self, wp: WPARAM, ack: Option<u32>, mut packet: impl FnMut(MSG)) {
        // The first packet was already removed by the caller. Count acks too
        // so a producer cannot starve other work with a continuous stream.
        for _ in 1..MAX_PACKETS {
            let mut queued = MSG::default();
            if !PeekMessageW(&mut queued, None, 0, 0, PM_NOREMOVE).as_bool() {
                break;
            }
            // PeekMessage can dispatch sent messages. A retired owner must not
            // consume an acknowledgement (or wheel) for a reused window handle.
            if !(self.owns)() {
                break;
            }
            if queued.hwnd == self.hwnd && Some(queued.message) == ack {
                let message = queued.message;
                if PeekMessageW(&mut queued, Some(self.hwnd), message, message, PM_REMOVE).as_bool()
                {
                    DispatchMessageW(&queued);
                }
                continue;
            }
            if queued.message != WM_MOUSEWHEEL
                || (queued.hwnd != self.hwnd && Some(queued.hwnd) != self.proxy)
                || queued.wParam.0 as u16 != wp.0 as u16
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
            packet(queued);
        }
    }
}
fn pointer(lp: LPARAM) -> (i32, i32) {
    (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32)
}
fn steps(wp: WPARAM) -> f32 {
    f32::from((wp.0 >> 16) as i16) / 120.0
}

pub struct OpacityBurst {
    deltas: [i16; MAX_PACKETS],
    len: usize,
}
impl OpacityBurst {
    pub fn apply(&self, initial: f32, locked: bool) -> f32 {
        let mut current = initial;
        for &delta in &self.deltas[..self.len] {
            let floor = if locked && delta < 0 {
                current.min(0.05)
            } else {
                0.0
            };
            current = (current + f32::from(delta) * 0.001).clamp(floor, 1.0);
        }
        current
    }
}
#[cfg(test)]
#[path = "pin_wheel_window_tests.rs"]
mod tests;
