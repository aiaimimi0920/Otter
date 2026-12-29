//! Tab boolean-selection controller: Alt system-menu guard, Tab mid-drag handoff, and pointer dispatch.
use super::{boolean_dim::refresh, *};
use otter_core::{
    capture_boolean_region::{BooleanOp, BooleanRegion, EvaluatedRegion, GapFill, Step},
    capture_drag_gesture::Gesture,
};
use std::rc::Rc;

#[path = "capture_boolean_actions.rs"]
mod actions;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    InitialDrag,
    Box {
        op: BooleanOp,
        press: POINT,
        gesture: Gesture,
        rect: Option<[i32; 4]>,
    },
    Transform {
        handle: Option<usize>,
        press: POINT,
        before_bbox: [i32; 4],
    },
}

pub(super) struct Controller {
    pub active: bool,
    pub region: BooleanRegion,
    pub gap: GapFill,
    pub drag: Option<Drag>,
    pub(super) drag_before: Vec<Step>,
    pub gap_hit: Cell<Option<RECT>>,
    pub(super) preview: Option<Rc<EvaluatedRegion>>,
}

impl Controller {
    pub(super) fn new(w: i32, h: i32) -> Self {
        Self {
            active: false,
            region: BooleanRegion::new([w, h]),
            gap: GapFill::default(),
            drag: None,
            drag_before: Vec::new(),
            gap_hit: Cell::new(None),
            preview: None,
        }
    }
    pub(super) fn draft(
        &self,
        model: &crate::desktop::capture_selection::Selection,
    ) -> Option<Step> {
        match self.drag {
            Some(Drag::InitialDrag) => model.rect.map(|r| Step {
                op: BooleanOp::Union,
                rect: rect_arr(r),
            }),
            Some(Drag::Box {
                op,
                rect: Some(rect),
                ..
            }) => Some(Step { op, rect }),
            _ => None,
        }
    }
}

pub(super) fn rect_arr(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

pub(super) unsafe fn handle_sys_alt(state: &Selection, msg: u32, wp: WPARAM) -> bool {
    if msg == WM_SYSCOMMAND && (wp.0 & 0xFFF0) == SC_KEYMENU as usize {
        return state.boolean.borrow().active;
    }
    if matches!(msg, WM_SYSKEYDOWN | WM_SYSKEYUP | WM_KEYUP)
        && wp.0 == VK_MENU.0 as usize
        && state.boolean.borrow().active
    {
        actions::cursor(state, msg == WM_SYSKEYDOWN);
        state.redraw();
        return msg != WM_KEYUP;
    }
    false
}

pub(super) unsafe fn intercept_tab(
    hwnd: HWND,
    state: &Selection,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    // Bare Tab keeps a live drag. Shift+Tab belongs to the loupe, even during refinement.
    if msg != WM_KEYDOWN
        || wp.0 != VK_TAB.0 as usize
        || [VK_CONTROL, VK_SHIFT, VK_MENU]
            .iter()
            .any(|key| GetKeyState(key.0 as i32) < 0)
    {
        return false;
    }
    if lp.0 & (1 << 30) != 0 {
        return true;
    }
    let mut ctrl = state.boolean.borrow_mut();
    if !ctrl.active {
        ctrl.active = true;
        state.adjusting.set(false);
        let mut m = state.model.get();
        if m.is_dragging() {
            ctrl.drag = Some(Drag::InitialDrag);
        } else if let Some(r) = m.rect.take() {
            state.model.set(m);
            let _ = ctrl.region.push_step(Step {
                op: BooleanOp::Union,
                rect: rect_arr(r),
            });
        }
        drop(ctrl);
        refresh(hwnd, state);
    }
    true
}

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &Selection,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let pt = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let alt = GetKeyState(VK_MENU.0 as i32) < 0;
    match msg {
        WM_SETCURSOR => {
            actions::cursor(state, alt);
            return Some(LRESULT(1));
        }
        WM_LBUTTONDOWN => {
            let hit_gap = !alt
                && state
                    .boolean
                    .borrow()
                    .gap_hit
                    .get()
                    .is_some_and(|r| PtInRect(&r, pt).as_bool());
            if hit_gap {
                let next = state.boolean.borrow().gap.next();
                state.boolean.borrow_mut().gap = next;
                state.redraw();
                return Some(LRESULT(0));
            }
            state.pointer.set(Some(pt));
            state.last_motion.set(Some(std::time::Instant::now()));
            let picked = crate::desktop::capture_windows::pick(&state.windows, pt);
            let el = state.element.borrow();
            if el.point() != Some(pt) && !el.recognizes(pt, state.origin, picked) {
                state.hover.set(picked);
            }
            drop(el);
            element::stop(hwnd, state);
            let tol = actions::tolerance(state);
            let mut c = state.boolean.borrow_mut();
            let bbox = c.bounds();
            c.drag = if let (false, Some(b)) = (alt, bbox) {
                let handle = actions::hit_outer_handle(b, pt, tol);
                (handle.is_some() || actions::in_box(b, pt)).then(|| {
                    c.drag_before = c.region.steps().to_vec();
                    Drag::Transform {
                        handle,
                        press: pt,
                        before_bbox: b,
                    }
                })
            } else {
                let op = if alt {
                    c.region.smart_alt_op(pt.x, pt.y)
                } else {
                    BooleanOp::Union
                };
                Some(Drag::Box {
                    op,
                    press: pt,
                    gesture: Gesture::new([pt.x, pt.y]),
                    rect: None,
                })
            };
            let started = c.drag.is_some();
            drop(c);
            if started {
                state.press.set(Some(pt));
                SetCapture(hwnd);
            }
            state.redraw();
        }
        WM_MOUSEMOVE => {
            if state.pointer.replace(Some(pt)) == Some(pt) {
                return Some(LRESULT(0));
            }
            state.last_motion.set(Some(std::time::Instant::now()));
            if GetCapture() == hwnd {
                if actions::step_drag(state, pt, wp, false) {
                    refresh(hwnd, state);
                }
            } else {
                let picked = crate::desktop::capture_windows::pick(&state.windows, pt);
                state.hover.set(picked);
                element::moved(hwnd, state, pt);
                if alt {
                    state.redraw();
                }
            }
            actions::cursor(state, alt);
            state.hud.schedule(hwnd);
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            actions::step_drag(state, pt, wp, true);
            let _ = ReleaseCapture();
            refresh(hwnd, state);
        }
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_RBUTTONDOWN => {
            let had = actions::cancel_drag(state);
            if msg == WM_RBUTTONDOWN && !had {
                state.done.set(true);
            } else if had {
                if msg != WM_CAPTURECHANGED && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                refresh(hwnd, state);
            }
        }
        WM_KEYDOWN => return actions::dispatch_key(hwnd, state, wp, lp),
        WM_CLOSE | WM_DESTROY | WM_DISPLAYCHANGE => state.done.set(true),
        _ => return None,
    }
    Some(LRESULT(0))
}
