//! The wheel immediately commits the complete target; the timer only retires previews after idle, without interpolation or queued catch-up.
use super::{PinRect, State};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
const TIMER: usize = 0x4f5d;
const OPACITY_TIMER: usize = 0x4f5e;
const IDLE: Duration = Duration::from_millis(180);
const OPACITY_IDLE: Duration = Duration::from_millis(90);
#[derive(Clone, Copy)]
struct Motion {
    last: PinRect,
    received: Instant,
}
#[derive(Default)]
pub(in crate::desktop) struct Animation {
    motion: Cell<Option<Motion>>,
    opacity_wheel: Cell<Option<Instant>>,
    moving: Cell<bool>,
    closing: Cell<bool>,
    move_escape: RefCell<Option<super::move_escape::Guard>>,
    pub(super) parked: Cell<bool>,
    pub(super) refreshing: Cell<bool>,
    pub(super) preview: RefCell<Option<Rc<super::preview::Preview>>>,
    pub(super) click: Cell<Option<super::preview::Click>>,
}
/// Only an admitted close owns this scope. A failed hide must not disable
/// later handoffs, and a nested WM_CLOSE must not start another destruction.
pub(in crate::desktop) struct Closing<'a>(&'a Cell<bool>);
impl Drop for Closing<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}
pub(in crate::desktop) fn begin_close(state: &State) -> Option<Closing<'_>> {
    let closing = &state.pin_animation.closing;
    (!closing.replace(true)).then(|| Closing(closing))
}
#[cfg(test)]
impl Animation {
    pub(in crate::desktop) fn clear_click(&self) {
        self.click.set(None);
    }
    pub(in crate::desktop) fn has_click(&self) -> bool {
        self.click.get().is_some()
    }
}
pub(in crate::desktop) fn busy(state: &State) -> bool {
    moving(state) || zoom_busy(state)
}
pub(in crate::desktop) fn zoom_busy(state: &State) -> bool {
    state.pin_animation.motion.get().is_some()
        || (super::preview::active(state)
            && (!state.pin_animation.parked.get() || state.error.borrow().is_some()))
}
pub(in crate::desktop) fn wheel_spinning(state: &State) -> bool {
    state.pin_animation.motion.get().is_some() || state.pin_animation.opacity_wheel.get().is_some()
}
pub(super) unsafe fn defer_opacity_sidebar(hwnd: HWND, state: &State) {
    if !crate::desktop::pin_settings::is_open(state) {
        return;
    }
    state.pin_animation.opacity_wheel.set(Some(Instant::now()));
    if SetTimer(Some(hwnd), OPACITY_TIMER, 32, None) == 0 {
        state.pin_animation.opacity_wheel.set(None);
    }
}
pub(in crate::desktop) fn moving(state: &State) -> bool {
    state.pin_animation.moving.get()
}
unsafe fn rect(hwnd: HWND) -> Option<PinRect> {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).ok()?;
    Some(PinRect {
        x: r.left,
        y: r.top,
        width: (r.right - r.left).max(1) as u32,
        height: (r.bottom - r.top).max(1) as u32,
    })
}
pub unsafe fn wheel(hwnd: HWND, state: &State, wp: WPARAM, lp: LPARAM) {
    let delta = (wp.0 >> 16) as i16;
    if delta == 0 || !state.lifetime.owns(hwnd) {
        return;
    }
    let Some(current) = rect(hwnd) else {
        return;
    };
    let wipe = crate::desktop::pin_image_wipe::active(state);
    if !wipe && super::stationary::active(state) && !super::preview::fresh(state) {
        if let Err(error) = super::stationary::refresh(hwnd, state) {
            *state.error.borrow_mut() = Some(error);
            return;
        }
    }
    if !super::preview::fresh(state) {
        cancel(hwnd, state);
    }
    let pointer = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let mut zoom = state.pin_zoom.get();
    let Some(mut target) = zoom.next(current, pointer, f32::from(delta) / 120.0) else {
        return;
    };
    // Coalesce only inputs from the same source with the same modifiers; self-generated geometry acks are not user-input barriers.
    // Do not cross keyboard, other-window, or mode messages, lose deltas, or render a frame for every obsolete size.
    let proxy = super::preview::handle(state);
    for _ in 0..255 {
        let mut queued = MSG::default();
        if !PeekMessageW(&mut queued, None, 0, 0, PM_NOREMOVE).as_bool() {
            break;
        }
        if queued.hwnd == hwnd && queued.message == crate::desktop::window_geometry_wake::MESSAGE {
            // This message only clears the pending flag; the application settles after this wheel handler returns, not at every old size.
            if PeekMessageW(
                &mut queued,
                Some(hwnd),
                queued.message,
                queued.message,
                PM_REMOVE,
            )
            .as_bool()
            {
                DispatchMessageW(&queued);
            }
            continue;
        }
        if queued.message != WM_MOUSEWHEEL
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
        let pointer = (
            queued.lParam.0 as i16 as i32,
            (queued.lParam.0 >> 16) as i16 as i32,
        );
        let delta = (queued.wParam.0 >> 16) as i16;
        if let Some(next) = zoom.next(target, pointer, f32::from(delta) / 120.0) {
            target = next;
        }
    }
    if !state.lifetime.owns(hwnd) {
        return;
    }
    state.pin_zoom.set(zoom);
    if target == current {
        return;
    }
    if wipe {
        if super::preview::active(state) || !super::presentation::apply(hwnd, state, target) {
            state.pin_zoom.set(Default::default());
        }
        return;
    }
    state.pin_animation.parked.set(false);
    let viewport = super::fitted_viewport(hwnd, state, (target.width as i32, target.height as i32));
    // Start directly at the target to avoid painting both current and target on the first notch.
    if !super::preview::active(state) {
        if let Err(error) = super::preview::begin_with_viewport(hwnd, state, target, viewport) {
            state.pin_zoom.set(Default::default());
            *state.error.borrow_mut() = Some(error);
            return;
        }
    } else {
        // Finish expensive software painting first, then commit host geometry and the continuously present shared white border.
        if let Err(error) = super::preview::present_with_viewport(hwnd, state, target, viewport) {
            cancel(hwnd, state);
            *state.error.borrow_mut() = Some(error);
            return;
        }
    }
    if !super::presentation::apply(hwnd, state, target) {
        cancel(hwnd, state);
        state.pin_zoom.set(Default::default());
        return;
    }
    state.pin_animation.motion.set(Some(Motion {
        last: target,
        received: Instant::now(),
    }));
    if SetTimer(Some(hwnd), TIMER, 32, None) == 0 {
        cancel(hwnd, state);
        *state.error.borrow_mut() = Some(windows::core::Error::from_win32());
    }
}
unsafe fn cancel(hwnd: HWND, state: &State) {
    // Hide/destruction can synchronously send WM_SHOWWINDOW or WM_CANCELMODE.
    // Keep the masked preview until WM_DESTROY releases it without painting a
    // final frame onto a retiring HWND. Ordinary temporary hides still restore.
    if state.pin_animation.closing.get() && super::preview::active(state) {
        return;
    }
    state.pin_animation.parked.set(false);
    if state.pin_animation.motion.take().is_some() {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    if state.pin_animation.opacity_wheel.take().is_some() {
        let _ = KillTimer(Some(hwnd), OPACITY_TIMER);
    }
    super::preview::finish(hwnd, state, true);
}
pub(in crate::desktop) unsafe fn stop(hwnd: HWND, state: &State) {
    cancel(hwnd, state);
}
pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
) -> Option<LRESULT> {
    if matches!(
        msg,
        WM_ENTERSIZEMOVE
            | WM_SIZE
            | WM_DPICHANGED
            | WM_DISPLAYCHANGE
            | WM_SHOWWINDOW
            | WM_POWERBROADCAST
            | WM_THEMECHANGED
            | WM_DWMCOMPOSITIONCHANGED
    ) {
        super::preview::invalidate(state);
    }
    if msg == WM_ENTERSIZEMOVE {
        if !super::stationary::active(state) {
            cancel(hwnd, state);
        }
        state.pin_animation.parked.set(false);
        state.pin_animation.moving.set(true);
        if state.pin_animation.move_escape.borrow().is_none() {
            match super::move_escape::Guard::begin(hwnd) {
                Ok(guard) => *state.pin_animation.move_escape.borrow_mut() = Some(guard),
                Err(error) => *state.error.borrow_mut() = Some(error),
            }
        }
        super::movement::begin(hwnd, state);
    } else if msg == WM_EXITSIZEMOVE {
        state.pin_animation.moving.set(false);
        state.pin_animation.move_escape.borrow_mut().take();
        if !super::stationary::park(state) {
            cancel(hwnd, state);
        }
    } else if matches!(msg, WM_CANCELMODE | WM_DESTROY | WM_NCDESTROY) {
        state.pin_animation.moving.set(false);
        state.pin_animation.move_escape.borrow_mut().take();
    }
    if matches!(msg, WM_DESTROY | WM_NCDESTROY) {
        state.pin_animation.parked.set(false);
        super::preview::finish(hwnd, state, false);
    }
    if msg == WM_SHOWWINDOW && wp.0 == 0 && super::stationary::active(state) {
        cancel(hwnd, state);
    }
    if matches!(
        msg,
        WM_DESTROY
            | WM_NCDESTROY
            | WM_CANCELMODE
            | WM_LBUTTONDOWN
            | WM_NCLBUTTONDOWN
            | WM_CONTEXTMENU
    ) || (msg == WM_KEYDOWN && !matches!(wp.0, 0x11 | 0xa2 | 0xa3))
    {
        let continuing_pan = matches!(msg, WM_LBUTTONDOWN | WM_NCLBUTTONDOWN)
            && super::stationary::active(state)
            && super::stationary::eligible(state);
        if !continuing_pan {
            cancel(hwnd, state);
        }
    }
    if msg == WM_TIMER && wp.0 == OPACITY_TIMER {
        if let Some(at) = state.pin_animation.opacity_wheel.get() {
            if at.elapsed() >= OPACITY_IDLE || !IsWindowVisible(hwnd).as_bool() {
                state.pin_animation.opacity_wheel.set(None);
                let _ = KillTimer(Some(hwnd), OPACITY_TIMER);
            }
        } else {
            let _ = KillTimer(Some(hwnd), OPACITY_TIMER);
        }
        return Some(LRESULT(0));
    }
    if msg != WM_TIMER || wp.0 != TIMER {
        return None;
    }
    let Some(motion) = state.pin_animation.motion.get() else {
        return Some(LRESULT(0));
    };
    let blocked = state.group_locked.get()
        || state.group_hidden.get()
        || state.session_end.paused()
        || !IsWindowVisible(hwnd).as_bool()
        || !crate::desktop::capture_input::exclusive_available(state)
        || state.canvas.borrow().blocks_wheel();
    if blocked || rect(hwnd) != Some(motion.last) || !super::preview::fresh(state) {
        cancel(hwnd, state);
    } else if motion.received.elapsed() >= IDLE {
        state.pin_animation.motion.set(None);
        let _ = KillTimer(Some(hwnd), TIMER);
        if !super::stationary::park(state) {
            cancel(hwnd, state);
        }
    }
    Some(LRESULT(0))
}
#[cfg(test)]
pub(in crate::desktop) unsafe fn settle(hwnd: HWND, state: &State) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while wheel_spinning(state) {
        assert!(Instant::now() < deadline, "zoom timer did not finish");
        let mut message = MSG::default();
        if PeekMessageW(&mut message, Some(hwnd), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
