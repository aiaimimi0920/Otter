//! Translation pointer dispatch. Pointer moves only redraw when crossing a block or entering/leaving the window.
use super::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;

unsafe fn hover(hwnd: HWND, state: &State, msg: u32, p: Point) {
    let mut c = state.canvas.borrow_mut();
    let viewport = c.viewport;
    let Some(l) = c.translation.as_mut() else {
        return;
    };
    let previous = l.hover.replace(p);
    let changed = previous.is_none_or(|old| l.hit(viewport, old) != l.hit(viewport, p));
    drop(c);
    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        hwndTrack: hwnd,
        dwFlags: TME_LEAVE
            | if msg == WM_NCMOUSEMOVE {
                TME_NONCLIENT
            } else {
                TRACKMOUSEEVENT_FLAGS(0)
            },
        dwHoverTime: 0,
    });
    if changed {
        redraw(hwnd, state);
    }
}

pub(super) unsafe fn dispatch(hwnd: HWND, state: &State, msg: u32, lp: LPARAM) -> Option<LRESULT> {
    let handled = Some(LRESULT(0));
    if matches!(msg, WM_MOUSELEAVE | WM_NCMOUSELEAVE) {
        if update(state, |l| l.hover.take().is_some()) {
            redraw(hwnd, state);
        }
        return None;
    }
    if !matches!(
        msg,
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSEMOVE | WM_NCMOUSEMOVE
    ) {
        return None;
    }
    let held = state.translation_input.press.borrow().is_some()
        || state
            .canvas
            .borrow()
            .translation
            .as_ref()
            .is_some_and(|l| l.mouse_peek);
    let motion = matches!(msg, WM_MOUSEMOVE | WM_NCMOUSEMOVE);
    if !allowed(state, !motion || held) {
        if held {
            cancel(hwnd, state, false);
        }
        return None;
    }
    let (p, location) = point(hwnd, lp, msg == WM_NCMOUSEMOVE)?;
    if motion {
        hover(hwnd, state, msg, p);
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
        if update(state, |l| std::mem::take(&mut l.mouse_peek)) {
            redraw(hwnd, state);
        }
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        if let Some(press) = press.filter(|b| !moved(b.point, p)) {
            if update(state, |l| l.render == press.generation && !l.peek()) {
                report(edit::begin(hwnd, state, press.block));
            }
        }
        return handled;
    }
    let (button, hit, generation) = {
        let c = state.canvas.borrow();
        let l = c.translation.as_ref().unwrap();
        (
            hud::hit(&c, p),
            (!l.peek()).then(|| l.hit(c.viewport, p)).flatten(),
            l.render.clone(),
        )
    };
    if msg == WM_RBUTTONUP {
        super::super::translation_menu::open(hwnd, state, hit?, generation, location);
        return handled;
    }
    if msg != WM_LBUTTONDOWN {
        return None;
    }
    if state.translation_input.edit.borrow().is_some() {
        report(edit::finish(hwnd, state, true));
        if state.translation_input.edit.borrow().is_some() {
            return handled;
        }
    }
    match button {
        Some(hud::Button::Mode) => report(layer::change(hwnd, state, |t, b| {
            t.toggle_mode(&b.key);
            true
        })),
        Some(hud::Button::Peek) => {
            update(state, |l| {
                l.mouse_peek = true;
                true
            });
            SetCapture(hwnd);
            redraw(hwnd, state);
        }
        None => {
            *state.translation_input.press.borrow_mut() = Some(Press {
                point: p,
                block: hit?,
                generation,
            });
            SetCapture(hwnd);
        }
    }
    handled
}
