//! Host-only A/B presentation and pointer capture; neither affects the document or formal ports.
use super::{canvas::Canvas, loom_result_state::OutputStamp, State};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, LoadCursorW, SetCursor, HTCLIENT, IDC_SIZENS, IDC_SIZEWE,
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_SETCURSOR,
    WM_SHOWWINDOW,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Axis {
    X,
    Y,
}

impl Axis {
    pub(super) fn along(self, x: f32, y: f32) -> f32 {
        match self {
            Self::X => x,
            Self::Y => y,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::X,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Divider {
    pub(super) axis: Axis,
    pub(super) ratio: f32,
}

pub(super) struct Guide {
    pub(super) axis: Axis,
    pub(super) position: f32,
    pub(super) cross: f32,
}

impl Divider {
    pub(super) fn guides(self, width: f32, height: f32) -> [Guide; 2] {
        [(self.axis, self.ratio), (self.axis.other(), 1.0)].map(|(axis, ratio)| {
            let length = axis.along(width, height);
            let inset = 8.0_f32.min(length / 4.0);
            Guide {
                axis,
                position: (length * ratio).clamp(inset, length - inset),
                cross: axis.along(height, width),
            }
        })
    }
}

#[derive(Clone, Copy)]
struct Drag {
    axis: Axis,
    start: f32,
    last: f32,
    guide: f32,
}

pub(super) struct View {
    divider: Cell<Divider>,
    drag: Cell<Option<Drag>>,
    shown: RefCell<Option<OutputStamp>>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            divider: Cell::new(Divider {
                axis: Axis::X,
                ratio: 0.5,
            }),
            drag: Cell::new(None),
            shown: RefCell::new(None),
        }
    }
}

impl View {
    pub(super) fn divider(&self) -> Divider {
        self.divider.get()
    }

    #[cfg(test)]
    pub(super) fn split(&self) -> f32 {
        self.divider().ratio
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.get().is_some()
    }
}

pub(super) fn canvas_eligible(canvas: &Canvas) -> bool {
    canvas.pinned
        && canvas.tool == crate::editor::Tool::Pan
        && canvas.minified.is_none()
        && !canvas.crop_mode
        && !canvas.ruler.enabled
        && !canvas.display_waiting
        && !canvas.editor.has_edit_state()
        && canvas.editor.draft().is_none()
}

pub(super) fn active(state: &State) -> bool {
    state
        .execution_results
        .try_borrow()
        .is_ok_and(|results| results.current_wipe_frames(state).is_some())
        && state
            .canvas
            .try_borrow()
            .is_ok_and(|canvas| canvas_eligible(&canvas))
}

pub(super) unsafe fn sync(hwnd: HWND, state: &State) {
    if input_blocked(state) {
        cancel(hwnd, state);
    }
    let changed = {
        let results = state.execution_results.borrow();
        let current = results
            .image_wipe_stamp(state)
            .filter(|_| canvas_eligible(&state.canvas.borrow()));
        let mut shown = state.pin_image_wipe.shown.borrow_mut();
        if match (&*shown, &current) {
            (None, None) => true,
            (Some(old), Some(_)) => old.matches(&results),
            _ => false,
        } {
            return;
        }
        let replaced = shown.is_some();
        *shown = current;
        replaced
    };
    if changed {
        cancel(hwnd, state);
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}

fn input_blocked(state: &State) -> bool {
    state.session_end.paused()
        || state.group_hidden.get()
        || state.group_locked.get()
        || state.pin_locked.get()
        || state.click.active()
}

unsafe fn cancel(hwnd: HWND, state: &State) {
    if state.pin_image_wipe.drag.take().is_some() && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
}

pub(super) unsafe fn observe(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) {
    if msg == WM_CAPTURECHANGED {
        state.pin_image_wipe.drag.set(None);
    } else if matches!(
        msg,
        WM_CANCELMODE | WM_KILLFOCUS | WM_DESTROY | WM_DPICHANGED
    ) || msg == WM_SHOWWINDOW && wp.0 == 0
    {
        cancel(hwnd, state);
    }
}

unsafe fn geometry(hwnd: HWND) -> Option<(f32, f32, f32)> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect).ok()?;
    let dip = 96.0 / GetDpiForWindow(hwnd).max(1) as f32;
    let width = rect.right as f32 * dip;
    let height = rect.bottom as f32 * dip;
    (width > 0.0 && height > 0.0).then_some((width, height, dip))
}

fn hit(point: POINT, (width, height, dip): (f32, f32, f32), divider: Divider) -> Option<Guide> {
    let (x, y) = (point.x as f32 * dip, point.y as f32 * dip);
    if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
        return None;
    }
    divider
        .guides(width, height)
        .into_iter()
        .filter_map(|guide| {
            let distance = (guide.axis.along(x, y) - guide.position).abs();
            let radius = 8.0_f32.min(guide.axis.along(width, height) / 4.0);
            let on_handle =
                distance <= 7.0 && (guide.axis.along(y, x) - guide.cross / 2.0).abs() <= 12.0;
            (distance <= radius).then_some((guide, on_handle, distance))
        })
        // At crossings, prefer a handle over a bare line, then the closer line.
        .min_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)))
        .map(|(guide, _, _)| guide)
}

fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let view = &state.pin_image_wipe;
    if view.drag.get().is_some() && msg == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize {
        cancel(hwnd, state);
        return Some(LRESULT(0));
    }
    if !matches!(
        msg,
        WM_NCHITTEST
            | WM_SETCURSOR
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_MOUSEMOVE
            | WM_LBUTTONUP
    ) || matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP) && view.drag.get().is_none()
    {
        return None;
    }
    if input_blocked(state) || !active(state) {
        cancel(hwnd, state);
        return None;
    }
    let geometry @ (width, height, dip) = geometry(hwnd)?;
    let divider = view.divider();
    let coordinate =
        |axis: Axis, position: POINT| axis.along(position.x as f32, position.y as f32) * dip;
    let mut position = point(lp);
    let on_line = |position| hit(position, geometry, divider);
    match msg {
        WM_NCHITTEST => {
            if !ScreenToClient(hwnd, &mut position).as_bool() || on_line(position).is_none() {
                return None;
            }
            return Some(LRESULT(HTCLIENT as isize));
        }
        WM_SETCURSOR => {
            let axis = if let Some(drag) = view.drag.get() {
                drag.axis
            } else if lp.0 as u16 == HTCLIENT as u16
                && GetCursorPos(&mut position).is_ok()
                && ScreenToClient(hwnd, &mut position).as_bool()
            {
                on_line(position)?.axis
            } else {
                return None;
            };
            let cursor = match axis {
                Axis::X => IDC_SIZEWE,
                Axis::Y => IDC_SIZENS,
            };
            if let Ok(cursor) = LoadCursorW(None, cursor) {
                SetCursor(Some(cursor));
                return Some(LRESULT(1));
            }
            return None;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if view.dragging() {
                return Some(LRESULT(0));
            }
            let guide = on_line(position)?;
            if GetCapture().is_invalid()
                && super::procedure::focus_host(hwnd, state)
                && GetCapture().is_invalid()
            {
                SetCapture(hwnd);
                if state.lifetime.owns(hwnd) && GetCapture() == hwnd {
                    let start = coordinate(guide.axis, position);
                    view.drag.set(Some(Drag {
                        axis: guide.axis,
                        start,
                        last: start,
                        guide: guide.position,
                    }));
                }
            }
        }
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            if GetCapture() != hwnd {
                view.drag.set(None);
            } else if let Some(mut drag) = view.drag.get() {
                let current = coordinate(drag.axis, position);
                // Clicking a parked guide does not change direction until it moves.
                if current != drag.last {
                    drag.last = current;
                    view.drag.set(Some(drag));
                    let length = drag.axis.along(width, height);
                    let ratio = ((drag.guide + current - drag.start) / length).clamp(0.0, 1.0);
                    let next = Divider {
                        axis: drag.axis,
                        ratio,
                    };
                    if view.divider.replace(next) != next {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                if msg == WM_LBUTTONUP {
                    cancel(hwnd, state);
                }
            }
        }
        _ => unreachable!(),
    }
    Some(LRESULT(0))
}
