//! Keep single-click selection and caption dragging distinct from double-click editing.
use super::*;

pub(super) fn hit(c: &super::super::canvas::Canvas, p: Point) -> Option<usize> {
    let layer = c.translation.as_ref()?;
    let index = (!layer.peek())
        .then(|| layer.hit(c.viewport, p))
        .flatten()?;
    // The usual Select mode may start an annotation drag on this pixel. Do not mask it.
    if c.tool == Tool::Select && c.selection_enabled {
        let image = c.image_point(p, false)?;
        let annotation = unsafe {
            super::super::selection_hit::pick(&c.factory, &c.editor, image, 5. / c.viewport.scale)
        };
        if !matches!(annotation, Ok(None)) {
            return None;
        }
    }
    Some(index)
}

unsafe fn choose(hwnd: HWND, state: &State, target: Option<usize>) {
    if update(state, |l| {
        std::mem::replace(&mut l.target, target) != target
    }) {
        redraw(hwnd, state);
    }
}

pub(super) unsafe fn dispatch(hwnd: HWND, state: &State, msg: u32, lp: LPARAM) -> Option<LRESULT> {
    let handled = Some(LRESULT(0));
    if !matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_LBUTTONUP
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_MOUSEMOVE
            | WM_NCMOUSEMOVE
    ) {
        return None;
    }
    let held = state.translation_input.press.borrow().is_some();
    let ocr_only = state
        .canvas
        .borrow()
        .translation
        .as_ref()
        .is_some_and(|l| l.blocks.ocr_only);
    let motion = matches!(msg, WM_MOUSEMOVE | WM_NCMOUSEMOVE);
    if !can_interact(state) || !held && modifiers() {
        state.translation_input.last_click.borrow_mut().take();
        if held {
            cancel(hwnd, state, false);
        }
        return None;
    }
    let (p, location) = point(hwnd, lp, msg == WM_NCMOUSEMOVE)?;
    // The Surface owns both original and committed rows. A fast second press
    // may be WM_LBUTTONDBLCLK; it must still allow a drag before editing.
    if ocr_only && !held {
        if motion || matches!(msg, WM_RBUTTONDOWN | WM_RBUTTONUP) {
            return None;
        }
        if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK)
            && state.translation_input.edit.borrow().is_some()
            && hit(&state.canvas.borrow(), p).is_some()
        {
            // Settle the previous row before capturing the next press. Otherwise
            // the first commit rebuilds the Surface and cancels this very click.
            report(edit::finish(hwnd, state, true));
            if state.translation_input.edit.borrow().is_some() {
                return handled;
            }
            report(super::super::extension_overlay::sync(hwnd, state).map(|_| ()));
            if !can_interact(state) {
                return None;
            }
        }
        if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK)
            && (super::super::extension_input::views(state)
                .is_some_and(|v| v.hit([p.x, p.y]).is_some())
                // Do not open a direct editor over a row omitted for privacy.
                || state.canvas.borrow().editor.elements().iter().any(crate::editor::is_privacy_redaction))
        {
            state.translation_input.last_click.borrow_mut().take();
            return None;
        }
        if msg == WM_LBUTTONDBLCLK {
            state.translation_input.last_click.borrow_mut().take();
            let block = hit(&state.canvas.borrow(), p)?;
            if super::super::procedure::focus_host(hwnd, state) {
                report(edit::begin_at(hwnd, state, block, Some(location)));
            }
            return handled;
        }
    }
    if motion {
        if !held {
            let target = hit(&state.canvas.borrow(), p);
            choose(hwnd, state, target);
        }
        if state
            .translation_input
            .press
            .borrow()
            .as_ref()
            .is_some_and(|press| moved(press.point, p))
        {
            state.translation_input.press.borrow_mut().take();
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let packed = ((location.x as u16 as u32) | ((location.y as u16 as u32) << 16)) as isize;
            SendMessageW(
                hwnd,
                WM_NCLBUTTONDOWN,
                Some(WPARAM(HTCAPTION as usize)),
                Some(LPARAM(packed)),
            );
            return handled;
        }
        return held.then_some(LRESULT(0));
    }
    if msg == WM_LBUTTONUP && held {
        let press = state.translation_input.press.borrow_mut().take();
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        if let Some(press) = press.filter(|b| !moved(b.point, p) && !modifiers()) {
            let same = {
                let c = state.canvas.borrow();
                c.translation
                    .as_ref()
                    .is_some_and(|l| Arc::ptr_eq(&l.render.0.identity, &press.generation))
                    && hit(&c, p) == Some(press.block)
            };
            if same && (press.double || ocr_only) {
                report(edit::begin_at(
                    hwnd,
                    state,
                    press.block,
                    ocr_only.then_some(location),
                ));
            } else if same {
                *state.translation_input.last_click.borrow_mut() =
                    Some((OcrClick::new(press.block, location), press.generation));
            }
        }
        return handled;
    }
    let target = {
        let c = state.canvas.borrow();
        hit(&c, p)
    };
    if msg == WM_RBUTTONUP {
        let generation = state.canvas.borrow().translation.as_ref()?.render.clone();
        super::super::translation_menu::open(hwnd, state, target?, generation, location);
        return handled;
    }
    if msg == WM_RBUTTONDOWN {
        state.translation_input.last_click.borrow_mut().take();
    }
    if !matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
        return None;
    }
    let last = state.translation_input.last_click.borrow_mut().take();
    let block = target?;
    if state.translation_input.edit.borrow().is_some() {
        report(edit::finish(hwnd, state, true));
        if state.translation_input.edit.borrow().is_some() {
            return handled;
        }
    }
    if !super::super::procedure::focus_host(hwnd, state) {
        return handled;
    }
    if !ocr_only {
        choose(hwnd, state, target);
    }
    let c = state.canvas.borrow();
    let generation = c.translation.as_ref()?.render.0.identity.clone();
    drop(c);
    let double = last.is_some_and(|(first, id)| {
        Arc::ptr_eq(&id, &generation)
            && if ocr_only {
                OcrClick::new(block, location).follows(first)
            } else {
                msg == WM_LBUTTONDBLCLK && first.row == block
            }
    });
    *state.translation_input.press.borrow_mut() = Some(Press {
        point: p,
        block,
        generation,
        double,
    });
    SetCapture(hwnd);
    handled
}
