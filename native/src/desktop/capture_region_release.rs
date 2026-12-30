//! Ordinary capture selects rectangles using only a nearly transparent input layer and click-through decoration layer; no desktop freezing or pixel reads.
use super::*;
use otter_core::capture_commit_intent::Intent;
#[path = "capture_action_bar.rs"]
pub(in crate::desktop) mod bar;
#[path = "capture_boolean_controller.rs"]
mod boolean_ctrl;
#[path = "capture_boolean_dim.rs"]
mod boolean_dim;
#[path = "capture_boolean_paint.rs"]
mod boolean_paint;
#[path = "capture_region_cycle.rs"]
mod cycle;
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
    Tutorial,
}
impl Purpose {
    fn window_or_region(self) -> bool {
        matches!(self, Self::Recording | Self::Tutorial)
    }

    fn title(self) -> &'static str {
        crate::ui_text::text(match self {
            Self::Recording => "record-select-title",
            Self::Tutorial => "capture-region-tutorial-title",
            Self::Delayed => "tray-delay",
            Self::Ordinary => "capture-region-quick-title",
        })
    }
}
#[path = "capture_delay_hud.rs"]
mod delay;
struct Selection {
    delay: Cell<delay::Seconds>,
    purpose: Purpose,
    whole: Cell<bool>,
    clicked_window: Cell<bool>,
    element: std::cell::RefCell<element::Hover>,
    intent: Cell<Intent>,
    cycle: std::cell::RefCell<cycle::CycleState>,
    adjusting: Cell<bool>,
    hud: crate::desktop::capture_loupe_window::Selector,
    origin: POINT,
    model: Cell<super::super::capture_selection::Selection>,
    windows: Vec<RECT>,
    hover: Cell<Option<RECT>>,
    press: Cell<Option<POINT>>,
    pointer: Cell<Option<POINT>>,
    last_motion: Cell<Option<std::time::Instant>>,
    color: Cell<Option<(POINT, Option<[u8; 3]>)>>,
    done: Cell<bool>,
    accepted: Cell<bool>,
    failed: Cell<bool>,
    outline: Cell<HWND>,
    dim: Cell<HWND>,
    boolean: std::cell::RefCell<boolean_ctrl::Controller>,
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
    regions: crate::capture_last_region::RecentRegions,
    prefill: Option<crate::capture_last_region::Last>,
    preset_intent: Option<Intent>,
) -> Result<Option<super::super::capture_boolean_mask_delivery::SelectedCapture>> {
    let screen = virtual_screen()?;
    window::select_capture_with_preset(
        screen,
        windows,
        targets,
        regions,
        prefill,
        true,
        Purpose::Ordinary,
        preset_intent,
        |_| {},
    )
    .map(|s| s.map(|(selected, _)| selected))
}
pub(in crate::desktop) fn delayed(
    windows: Vec<RECT>,
    last: Option<crate::capture_last_region::Last>,
) -> Result<Option<RECT>> {
    select_mode(windows, last, Purpose::Delayed).map(|s| s.map(|(r, _, _)| r))
}
pub(in crate::desktop) fn record(windows: Vec<RECT>) -> Result<Option<(RECT, bool)>> {
    select_mode(windows, None, Purpose::Recording).map(|s| s.map(|(r, _, whole)| (r, whole)))
}
pub(in crate::desktop) fn tutorial(windows: Vec<RECT>) -> Result<Option<(RECT, bool)>> {
    select_mode(windows, None, Purpose::Tutorial).map(|s| s.map(|(r, _, whole)| (r, whole)))
}
pub(in crate::desktop) fn virtual_screen() -> Result<RECT> {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let right = left.checked_add(GetSystemMetrics(SM_CXVIRTUALSCREEN));
        let bottom = top.checked_add(GetSystemMetrics(SM_CYVIRTUALSCREEN));
        Ok(RECT {
            left,
            top,
            right: right.ok_or_else(|| Error::new(E_INVALIDARG, "Desktop width overflow"))?,
            bottom: bottom.ok_or_else(|| Error::new(E_INVALIDARG, "Desktop height overflow"))?,
        })
    }
}
fn select_mode(
    windows: Vec<RECT>,
    last: Option<crate::capture_last_region::Last>,
    purpose: Purpose,
) -> Result<Option<(RECT, Intent, bool)>> {
    select_with_targets(
        virtual_screen()?,
        windows,
        vec![],
        last,
        true,
        purpose,
        |_| {},
    )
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
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) use window::select_ordinary_test_preset as test_select_ordinary_with_preset;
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
    if hwnd == state.outline.get() || hwnd == state.dim.get() {
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    if state.done.get() {
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if state.purpose == Purpose::Delayed && delay::handle(state, message, wp, point) {
        return LRESULT(0);
    }
    if element::dispatch(hwnd, state, message, wp) {
        return LRESULT(0);
    }
    if state.purpose == Purpose::Ordinary
        && (boolean_ctrl::handle_sys_alt(state, message, wp)
            || boolean_ctrl::intercept_tab(hwnd, state, message, wp, lp))
    {
        return LRESULT(0);
    }
    // Only the first keydown changes the pending action. Keep the live drag and its bounds.
    if state.purpose == Purpose::Ordinary
        && message == WM_KEYDOWN
        && wp.0 == 0x51
        && [VK_CONTROL, VK_SHIFT, VK_MENU]
            .iter()
            .all(|k| GetKeyState(k.0 as i32) >= 0)
    {
        if lp.0 & (1 << 30) == 0 {
            state.intent.set(match state.intent.get() {
                Intent::Pin => Intent::QuickAccess,
                Intent::QuickAccess => Intent::Pin,
                _ => return LRESULT(0),
            });
            state.redraw();
        }
        return LRESULT(0);
    }
    let boolean_active = state.purpose == Purpose::Ordinary && state.boolean.borrow().active;
    let forward_hud = !boolean_active
        || message == crate::desktop::capture_loupe_window::UPDATE
        || (message == WM_KEYDOWN
            && matches!(wp.0, 0x5a | 0x57 | 0x09)
            && GetKeyState(VK_CONTROL.0 as i32) >= 0
            && GetKeyState(VK_MENU.0 as i32) >= 0);
    if forward_hud
        && state.hud.dispatch(
            hwnd,
            message,
            wp,
            lp,
            state.pointer.get(),
            state.model.get().rect,
            state.origin,
            None,
        )
    {
        return LRESULT(0);
    }
    let copy_mode = (message == WM_KEYDOWN && wp.0 == 0x43 && !state.purpose.window_or_region())
        .then(|| state.hud.get().and_then(|h| h.copy_key(lp)))
        .flatten();
    if boolean_active && (copy_mode.is_none() || state.boolean.borrow().drag.is_some()) {
        return boolean_ctrl::dispatch(hwnd, state, message, wp, lp)
            .unwrap_or_else(|| DefWindowProcW(hwnd, message, wp, lp));
    }
    let mut model = state.model.get();
    if model.modifier(message, wp, state.pointer.get()) {
        state.model.set(model);
        state.redraw();
        return LRESULT(0);
    }
    match message {
        WM_LBUTTONDBLCLK if state.purpose.window_or_region() => {
            if let Some(rect) = super::super::capture_windows::pick(&state.windows, point) {
                model.cancel_drag();
                model.rect = Some(rect);
                state.model.set(model);
                state.whole.set(true);
                state.accepted.set(true);
                state.done.set(true);
            }
        }
        WM_KEYDOWN if !state.purpose.window_or_region() && bar::nudge(hwnd, state, wp) => {}
        WM_KEYDOWN if cycle::handle_key(state, wp) => {}
        WM_LBUTTONDOWN => {
            state.cycle.borrow_mut().clear_badge();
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
            let in_click_deadzone = GetCapture() == hwnd
                && !state.adjusting.get()
                && state.hover.get().is_some()
                && state
                    .press
                    .get()
                    .is_some_and(|p| (point.x - p.x).abs().max((point.y - p.y).abs()) <= 3);
            if !in_click_deadzone {
                state
                    .hover
                    .set(super::super::capture_windows::pick(&state.windows, point));
            }
            if GetCapture() != hwnd && !state.adjusting.get() {
                element::moved(hwnd, state, point);
            }
            if GetCapture() == hwnd && !in_click_deadzone {
                let mut model = state.model.get();
                model.mouse(point, wp);
                state.model.set(model);
            }
            let after = state.preview();
            state.hud.schedule(hwnd);
            if before != after {
                if state.purpose == Purpose::Delayed && state.adjusting.get() {
                    state.redraw()
                } else {
                    state.redraw_change(before, after);
                }
            }
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            let press = state.press.take();
            let jitter = if state.hover.get().is_some() && !state.adjusting.get() {
                3
            } else {
                0
            };
            let clicked =
                press.is_some_and(|p| (point.x - p.x).abs().max((point.y - p.y).abs()) <= jitter);
            let mut model = state.model.get();
            if !clicked {
                model.mouse(point, wp);
            }
            model.release();
            if clicked && model.rect.is_none() && !state.purpose.window_or_region() {
                model.rect = state.hover.get();
                let top =
                    press.and_then(|p| super::super::capture_windows::pick(&state.windows, p));
                state
                    .clicked_window
                    .set(model.rect.is_some() && model.rect == top);
            } else {
                state.clicked_window.set(false);
            }
            state.model.set(model);
            if state.purpose == Purpose::Delayed {
                state.adjusting.set(model.rect.is_some());
                if let Some(h) = state.hud.get() {
                    h.hide()
                }
            } else if model.rect.is_some() && !state.adjusting.get() {
                if state.purpose == Purpose::Ordinary {
                    let released = Intent::release(
                        wp.0 & 8 != 0,
                        GetKeyState(VK_MENU.0 as i32) < 0,
                        wp.0 & 4 != 0,
                    );
                    if released != Intent::Pin {
                        state.intent.set(released);
                    }
                }
                state.accepted.set(true);
                state.done.set(true);
            }
            let _ = ReleaseCapture();
            state.redraw();
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            let mut model = state.model.get();
            if state.purpose == Purpose::Recording
                && model.is_dragging()
                && GetForegroundWindow() != hwnd
            {
                state.done.set(true);
            }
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
                && matches!(wp.0, 0x43 | 0x53 | 0x54)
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
                state.intent.set(match wp.0 {
                    0x54 => Intent::SilentOcr,
                    0x53 => Intent::QuickSave,
                    _ => Intent::CopyOnly,
                });
                state.accepted.set(true);
                state.done.set(true);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
        WM_KEYDOWN if copy_mode.is_some() && !state.model.get().is_dragging() => {
            let mut screen = POINT::default();
            if GetCursorPos(&mut screen).is_ok() && state.hud.get().is_some_and(|h| h.valid(screen))
            {
                state.color.set(Some((
                    POINT {
                        x: screen.x - state.origin.x,
                        y: screen.y - state.origin.y,
                    },
                    copy_mode.flatten(),
                )));
                state.done.set(true);
            }
        }
        WM_RBUTTONDOWN | WM_CLOSE | WM_DESTROY | WM_DISPLAYCHANGE => state.done.set(true),
        _ => return DefWindowProcW(hwnd, message, wp, lp),
    }
    LRESULT(0)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_boolean_delivery_tests.rs"]
mod boolean_delivery_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_boolean_region_tests.rs"]
mod boolean_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_region_release_tests.rs"]
mod tests;
