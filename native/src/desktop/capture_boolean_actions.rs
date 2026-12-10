//! Outer handle/edge hit-testing, active drag stepping, and keyboard shortcuts for boolean selection.
use super::super::*;
use super::{rect_arr, refresh, Controller, Drag};
use otter_core::capture_boolean_region::{resize_outer, translate_steps, BooleanOp, Step};

impl Controller {
    pub(super) fn bounds(&self) -> Option<[i32; 4]> {
        self.preview.as_ref().and_then(|eval| eval.outer_bounds)
    }
}

pub(super) fn hit_outer_handle(b: [i32; 4], pt: POINT, tol: i32) -> Option<usize> {
    let t2 = i64::from(tol) * i64::from(tol);
    let r = RECT {
        left: b[0],
        top: b[1],
        right: b[2],
        bottom: b[3],
    };
    crate::desktop::capture_selection::handles(r)
        .into_iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let d = i64::from(p.x - pt.x).pow(2) + i64::from(p.y - pt.y).pow(2);
            (d <= t2).then_some((i, d))
        })
        .min_by_key(|&(_, d)| d)
        .map(|(i, _)| i)
        .or_else(|| {
            let ix = pt.x >= b[0] - tol && pt.x <= b[2] + tol;
            let iy = pt.y >= b[1] - tol && pt.y <= b[3] + tol;
            [
                (ix && (pt.y - b[1]).abs() <= tol, 1),
                (iy && (pt.x - b[2]).abs() <= tol, 3),
                (ix && (pt.y - b[3]).abs() <= tol, 5),
                (iy && (pt.x - b[0]).abs() <= tol, 7),
            ]
            .into_iter()
            .find_map(|(hit, idx)| hit.then_some(idx))
        })
}

pub(super) fn in_box(b: [i32; 4], p: POINT) -> bool {
    p.x >= b[0] && p.x < b[2] && p.y >= b[1] && p.y < b[3]
}
pub(super) unsafe fn tolerance(state: &Selection) -> i32 {
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(state.outline.get()).clamp(96, 768);
    ((6 * dpi + 48) / 96) as i32
}
pub(super) unsafe fn cursor(state: &Selection, alt: bool) {
    let bbox = state.boolean.borrow().bounds();
    let id = match (alt, bbox, state.pointer.get()) {
        (false, Some(b), Some(p)) => hit_outer_handle(b, p, tolerance(state))
            .map(|h| [IDC_SIZENWSE, IDC_SIZENS, IDC_SIZENESW, IDC_SIZEWE][h & 3])
            .unwrap_or(if in_box(b, p) { IDC_SIZEALL } else { IDC_CROSS }),
        _ => IDC_CROSS,
    };
    if let Ok(c) = LoadCursorW(None, id) {
        SetCursor(Some(c));
    }
}

pub(super) unsafe fn step_drag(state: &Selection, pt: POINT, wp: WPARAM, commit: bool) -> bool {
    let (pan, sq) = (GetKeyState(VK_SPACE.0 as i32) < 0, wp.0 & 4 != 0);
    let mut ctrl = state.boolean.borrow_mut();
    let drag = if commit { ctrl.drag.take() } else { ctrl.drag };
    let mut changed = true;
    match drag {
        Some(Drag::Transform {
            handle,
            press: p,
            before_bbox,
        }) => {
            let (dx, dy, lim) = (pt.x - p.x, pt.y - p.y, ctrl.region.limit);
            let before = &ctrl.drag_before;
            let next = match handle {
                Some(h) => resize_outer(before, before_bbox, h, dx, dy, lim),
                None => translate_steps(before, before_bbox, dx, dy, lim),
            };
            changed = ctrl.region.steps() != next;
            let undo = commit.then(|| std::mem::take(&mut ctrl.drag_before));
            if changed || commit {
                ctrl.region.replace_steps(next, undo);
            }
        }
        Some(Drag::InitialDrag) => {
            let mut m = state.model.get();
            m.mouse(pt, wp);
            changed = m.rect != state.model.get().rect;
            if commit {
                m.release();
                let hover = (state.press.get() == Some(pt))
                    .then(|| state.hover.get())
                    .flatten();
                if let Some(r) = m.rect.take().or(hover) {
                    let _ = ctrl.region.push_step(Step {
                        op: BooleanOp::Union,
                        rect: rect_arr(r),
                    });
                }
            }
            state.model.set(m);
        }
        Some(Drag::Box {
            op,
            press: p,
            mut gesture,
            rect,
        }) => {
            let up = gesture.update([pt.x, pt.y], ctrl.region.limit, pan, sq);
            if commit {
                let click = (pt.x - p.x).abs().max((pt.y - p.y).abs()) < 2;
                let r = if click {
                    state.hover.get().map(rect_arr)
                } else {
                    up
                };
                if let Some(rect) = r {
                    let _ = ctrl.region.push_step(Step { op, rect });
                }
            } else {
                changed = rect != up;
                ctrl.drag = Some(Drag::Box {
                    op,
                    press: p,
                    gesture,
                    rect: up,
                });
            }
        }
        None => changed = false,
    }
    if commit {
        state.press.set(None);
    }
    changed
}

pub(super) fn cancel_drag(state: &Selection) -> bool {
    let mut c = state.boolean.borrow_mut();
    let (had, before) = (c.drag.take(), std::mem::take(&mut c.drag_before));
    match had {
        Some(Drag::InitialDrag) => {
            let mut model = state.model.get();
            model.cancel_drag();
            state.model.set(model);
        }
        Some(Drag::Transform { .. }) => c.region.replace_steps(before, None),
        _ => {}
    }
    state.press.set(None);
    had.is_some()
}

pub(super) unsafe fn dispatch_key(
    hwnd: HWND,
    state: &Selection,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
    let (ctrl_k, shift_k, alt_k) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
    match wp.0 as u16 {
        0x1B => state.done.set(true),
        k @ (0x0D | 0x43 | 0x53 | 0x54) if k == 0x0D || (ctrl_k && !shift_k && !alt_k) => {
            let can_accept = {
                let c = state.boolean.borrow();
                c.drag.is_none() && c.bounds().is_some()
            };
            if can_accept {
                let intent = match k {
                    0x43 => Intent::CopyOnly,
                    0x53 => Intent::QuickSave,
                    0x54 => Intent::SilentOcr,
                    _ if shift_k => Intent::ExportDialog,
                    _ => state.preset_intent.unwrap_or(Intent::Pin),
                };
                state.intent.set(intent);
                state.accepted.set(true);
                state.done.set(true);
            }
        }
        k @ (0x08 | 0x5A) if k == 0x08 || ctrl_k => {
            let changed = {
                let mut c = state.boolean.borrow_mut();
                c.drag.is_none() && c.region.undo()
            };
            if changed {
                refresh(hwnd, state);
            }
        }
        0x47 if !ctrl_k && !alt_k && (lp.0 & (1 << 30)) == 0 => {
            let next = state.boolean.borrow().gap.next();
            state.boolean.borrow_mut().gap = next;
            state.redraw();
        }
        k @ 0x25..=0x28 => {
            let s = if shift_k { 10 } else { 1 };
            let (dx, dy) = [(-s, 0), (0, -s), (s, 0), (0, s)][(k - 0x25) as usize];
            let mut c = state.boolean.borrow_mut();
            let moved = c.drag.is_none()
                && c.bounds().is_some_and(|b| {
                    let before = c.region.steps().to_vec();
                    let next = translate_steps(&before, b, dx, dy, c.region.limit);
                    if next == before {
                        return false;
                    }
                    c.region.replace_steps(next, Some(before));
                    true
                });
            drop(c);
            if moved {
                refresh(hwnd, state);
            }
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
