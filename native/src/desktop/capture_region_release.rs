//! Ordinary capture selects rectangles using only a nearly transparent input layer and click-through decoration layer; no desktop freezing or pixel reads.
use super::*;
use otter_core::capture_commit_intent::Intent;
#[path = "capture_action_bar.rs"]
pub(in crate::desktop) mod bar;
#[path = "capture_element_hover.rs"]
mod element;
#[path = "capture_region_release_paint.rs"]
mod paint;

const NON_RUDE: windows::core::PCWSTR = w!("NonRudeHWND");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Ordinary,
    Delayed,
    Recording,
}
struct Selection {
    purpose: Purpose,
    whole: Cell<bool>,
    element: std::cell::RefCell<element::Hover>,
    intent: Cell<Intent>,
    last: Option<crate::capture_last_region::Last>,
    adjusting: Cell<bool>,
    hud: crate::desktop::capture_loupe_window::Selector,
    origin: POINT,
    model: Cell<super::super::capture_selection::Selection>,
    windows: Vec<RECT>,
    hover: Cell<Option<RECT>>,
    press: Cell<Option<POINT>>,
    pointer: Cell<Option<POINT>>,
    last_motion: Cell<Option<std::time::Instant>>,
    color: Cell<Option<POINT>>,
    done: Cell<bool>,
    accepted: Cell<bool>,
    failed: Cell<bool>,
    outline: Cell<HWND>,
}
impl Selection {
    fn preview(&self) -> Option<RECT> {
        let model = self.model.get();
        model
            .rect
            .or_else(|| (!model.is_dragging()).then(|| self.hover.get()).flatten())
    }
    unsafe fn redraw(&self) {
        let _ = InvalidateRect(Some(self.outline.get()), None, false);
    }
    unsafe fn redraw_change(&self, before: Option<RECT>, after: Option<RECT>) {
        let outline = self.outline.get();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(outline).clamp(96, 768);
        super::drawing::invalidate_selection_change(outline, before, after, dpi);
    }
}
struct Class(HINSTANCE);
impl Drop for Class {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterClassW(w!("Otter.Native.ReleaseRegion"), Some(self.0));
        }
    }
}

pub(in crate::desktop) fn select(
    windows: Vec<RECT>,
    targets: Vec<super::super::capture_windows::Candidate>,
    last: Option<crate::capture_last_region::Last>,
) -> Result<Option<(RECT, Intent)>> {
    select_mode(windows, targets, last, Purpose::Ordinary).map(|s| s.map(|(r, i, _)| (r, i)))
}
pub(in crate::desktop) fn delayed(
    windows: Vec<RECT>,
    last: Option<crate::capture_last_region::Last>,
) -> Result<Option<RECT>> {
    select_mode(windows, vec![], last, Purpose::Delayed).map(|s| s.map(|(r, _, _)| r))
}
pub(in crate::desktop) fn record(windows: Vec<RECT>) -> Result<Option<(RECT, bool)>> {
    select_mode(windows, vec![], None, Purpose::Recording)
        .map(|s| s.map(|(r, _, whole)| (r, whole)))
}
fn select_mode(
    windows: Vec<RECT>,
    targets: Vec<super::super::capture_windows::Candidate>,
    last: Option<crate::capture_last_region::Last>,
    purpose: Purpose,
) -> Result<Option<(RECT, Intent, bool)>> {
    let screen = unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let right = left.checked_add(GetSystemMetrics(SM_CXVIRTUALSCREEN));
        let bottom = top.checked_add(GetSystemMetrics(SM_CYVIRTUALSCREEN));
        RECT {
            left,
            top,
            right: right.ok_or_else(|| Error::new(E_INVALIDARG, "Desktop width overflow"))?,
            bottom: bottom.ok_or_else(|| Error::new(E_INVALIDARG, "Desktop height overflow"))?,
        }
    };
    select_with_targets(screen, windows, targets, last, true, purpose, |_| {})
}
#[cfg(test)]
fn select_with(
    screen: RECT,
    windows: Vec<RECT>,
    visible: bool,
    ready: impl FnOnce(HWND),
) -> Result<Option<RECT>> {
    select_region(screen, windows, None, visible, ready)
}
#[cfg(test)]
fn select_region(
    screen: RECT,
    windows: Vec<RECT>,
    last: Option<crate::capture_last_region::Last>,
    visible: bool,
    ready: impl FnOnce(HWND),
) -> Result<Option<RECT>> {
    select_intent(screen, windows, last, visible, ready).map(|s| s.map(|(r, _)| r))
}
#[cfg(test)]
fn select_intent(
    screen: RECT,
    windows: Vec<RECT>,
    last: Option<crate::capture_last_region::Last>,
    visible: bool,
    ready: impl FnOnce(HWND),
) -> Result<Option<(RECT, Intent)>> {
    select_with_targets(
        screen,
        windows,
        vec![],
        last,
        visible,
        Purpose::Ordinary,
        ready,
    )
    .map(|s| s.map(|(r, i, _)| (r, i)))
}
#[path = "capture_region_release_window.rs"]
mod window;
use window::select_with_targets;
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    let state = &*pointer;
    if message == WM_PAINT {
        if let Err(error) = paint::paint(hwnd, state) {
            eprintln!("native-capture-release-paint: {error}");
            state.failed.set(true);
            state.done.set(true);
        }
        return LRESULT(0);
    }
    if message == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if message == WM_NCDESTROY {
        let _ = RemovePropW(hwnd, NON_RUDE);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    if hwnd == state.outline.get() {
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    if state.done.get() {
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if element::dispatch(hwnd, state, message, wp) {
        return LRESULT(0);
    }
    if state.hud.dispatch(
        hwnd,
        message,
        wp,
        lp,
        state.pointer.get(),
        state.model.get().rect,
        state.origin,
        None,
    ) {
        return LRESULT(0);
    }
    let mut model = state.model.get();
    if model.modifier(message, wp, state.pointer.get()) {
        state.model.set(model);
        state.redraw();
        return LRESULT(0);
    }
    match message {
        WM_LBUTTONDBLCLK if state.purpose == Purpose::Recording => {
            if let Some(rect) = super::super::capture_windows::pick(&state.windows, point) {
                model.cancel_drag();
                model.rect = Some(rect);
                state.model.set(model);
                state.whole.set(true);
                state.accepted.set(true);
                state.done.set(true);
            }
        }
        WM_KEYDOWN if state.purpose != Purpose::Recording && bar::nudge(hwnd, state, wp) => {}
        WM_KEYDOWN if region_keys(state, wp) => {}
        WM_LBUTTONDOWN => {
            state.pointer.set(Some(point));
            state.last_motion.set(Some(std::time::Instant::now()));
            let mut model = state.model.get();
            model.cancel_drag();
            let tolerance = if state.adjusting.get() {
                (6 * windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) / 96) as i32
            } else {
                model.rect = None;
                0
            };
            model.begin(point, tolerance);
            state.model.set(model);
            state.press.set(Some(point));
            let picked = super::super::capture_windows::pick(&state.windows, point);
            if state.element.borrow().point() != Some(point)
                && !state
                    .element
                    .borrow()
                    .recognizes(point, state.origin, picked)
            {
                state.hover.set(picked);
            }
            element::stop(hwnd, state);
            SetCapture(hwnd);
            state.redraw();
        }
        WM_MOUSEMOVE => {
            if state.pointer.replace(Some(point)) == Some(point) {
                return LRESULT(0);
            }
            state.last_motion.set(Some(std::time::Instant::now()));
            let before = state.preview();
            state
                .hover
                .set(super::super::capture_windows::pick(&state.windows, point));
            if GetCapture() != hwnd && !state.adjusting.get() {
                element::moved(hwnd, state, point);
            }
            if GetCapture() == hwnd {
                let mut model = state.model.get();
                model.mouse(point, wp);
                state.model.set(model);
            }
            let after = state.preview();
            state.hud.schedule(hwnd);
            if before != after {
                state.redraw_change(before, after);
            }
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            let mut model = state.model.get();
            model.mouse(point, wp);
            model.release();
            if state.press.take() == Some(point)
                && model.rect.is_none()
                && state.purpose != Purpose::Recording
            {
                model.rect = state.hover.get();
            }
            state.model.set(model);
            if model.rect.is_some() && !state.adjusting.get() {
                if state.purpose == Purpose::Ordinary {
                    state.intent.set(Intent::release(
                        wp.0 & 8 != 0,
                        GetKeyState(VK_MENU.0 as i32) < 0,
                        wp.0 & 4 != 0,
                    ));
                }
                state.accepted.set(true);
                state.done.set(true);
            }
            let _ = ReleaseCapture();
            state.redraw();
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            let mut model = state.model.get();
            model.cancel_drag();
            state.model.set(model);
            state.press.set(None);
            if message == WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            state.redraw();
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => state.done.set(true),
        WM_KEYDOWN
            if state.purpose == Purpose::Ordinary
                && wp.0 == 0x43
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && GetKeyState(VK_SHIFT.0 as i32) >= 0
                && GetKeyState(VK_MENU.0 as i32) >= 0 =>
        {
            if let Some(rect) = state.preview().filter(|&r| {
                super::super::capture_crop::screen_rectangle(state.origin, r)
                    .ok()
                    .is_some_and(|s| {
                        !state.adjusting.get()
                            || state.model.get().is_dragging()
                            || state.hud.get().is_some_and(|h| {
                                crate::capture_last_region::covered(
                                    [s.left, s.top, s.right, s.bottom],
                                    h.displays(),
                                )
                            })
                    })
            }) {
                let mut model = state.model.get();
                model.cancel_drag();
                model.rect = Some(rect);
                state.model.set(model);
                state.press.set(None);
                state.intent.set(Intent::CopyOnly);
                state.accepted.set(true);
                state.done.set(true);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
        WM_KEYDOWN
            if state.purpose != Purpose::Recording
                && wp.0 == 0x43
                && GetKeyState(VK_CONTROL.0 as i32) >= 0
                && !state.model.get().is_dragging() =>
        {
            let mut screen = POINT::default();
            if GetCursorPos(&mut screen).is_ok() && state.hud.get().is_some_and(|h| h.valid(screen))
            {
                state.color.set(Some(POINT {
                    x: screen.x - state.origin.x,
                    y: screen.y - state.origin.y,
                }));
                state.done.set(true);
            }
        }
        WM_RBUTTONDOWN | WM_CLOSE | WM_DESTROY | WM_DISPLAYCHANGE => state.done.set(true),
        _ => return DefWindowProcW(hwnd, message, wp, lp),
    }
    LRESULT(0)
}
unsafe fn region_keys(state: &Selection, wp: WPARAM) -> bool {
    let mut model = state.model.get();
    if model.is_dragging() {
        return false;
    }
    if wp.0 == b'R' as usize && !state.adjusting.get() {
        let Some(hud) = state.hud.get() else {
            return false;
        };
        if let Some([l, t, r, b]) = state
            .last
            .as_ref()
            .and_then(|last| last.restore(hud.displays()))
        {
            let (x, y) = (state.origin.x, state.origin.y);
            model.rect = Some(RECT {
                left: l - x,
                top: t - y,
                right: r - x,
                bottom: b - y,
            });
            state.model.set(model);
            state.adjusting.set(true);
            state.redraw();
        }
        return true;
    }
    if !state.adjusting.get() {
        return false;
    }
    let step = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
        10
    } else {
        1
    };
    let before = model.rect;
    match wp.0 as u16 {
        0x25 => model.nudge(-step, 0),
        0x26 => model.nudge(0, -step),
        0x27 => model.nudge(step, 0),
        0x28 => model.nudge(0, step),
        0x0d => {
            let Some(hud) = state.hud.get() else {
                return false;
            };
            if model
                .rect
                .and_then(|r| super::super::capture_crop::screen_rectangle(state.origin, r).ok())
                .is_some_and(|r| {
                    crate::capture_last_region::covered(
                        [r.left, r.top, r.right, r.bottom],
                        hud.displays(),
                    )
                })
            {
                state.accepted.set(true);
                state.done.set(true);
            }
            return true;
        }
        _ => return false,
    }
    state.model.set(model);
    if before != model.rect {
        state.redraw_change(before, model.rect);
    }
    true
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_region_release_tests.rs"]
mod tests;
