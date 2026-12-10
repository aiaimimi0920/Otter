//! Stop immediately at visibility/edit boundaries; never borrow Canvas across a window callback.
use super::*;
use otter_media::anim_sequence::Sequence;
use std::time::{Duration, Instant};

pub(in crate::desktop) unsafe fn replace(hwnd: HWND, state: &State, sequence: Option<Sequence>) {
    if let Some(mut old) = state.anim_pin.take() {
        old.stop_timer(hwnd);
    }
    state.anim_active.set(sequence.is_some());
    state.anim_pin.replace(sequence.map(Session::new));
    reconcile(hwnd, state);
}

fn held(state: &State, canvas: &super::super::Canvas) -> bool {
    canvas.crop_mode
        || canvas.editor.draft().is_some()
        || state.inline_text.borrow().is_some()
        || state.copy_job.borrow().is_some()
        || state.drag.is_busy()
        || state.open_job.borrow().is_some()
        || state.modals.blocked()
        || state.file_dialog.get()
        || state
            .frozen_library
            .try_borrow()
            .is_ok_and(|view| view.menu.is_some())
}

fn visible(hwnd: HWND, state: &State, canvas: &super::super::Canvas) -> bool {
    canvas.pinned
        && canvas.minified.is_none()
        && !state.group_hidden.get()
        && !state.shake.hidden.get()
        && !super::super::tray::is_hidden(state)
        && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

pub(in crate::desktop) unsafe fn reconcile(hwnd: HWND, state: &State) {
    if !state.anim_active.get() {
        return;
    }
    let Ok(mut slot) = state.anim_pin.try_borrow_mut() else {
        return;
    };
    let Some(s) = slot.as_mut() else { return };
    let Ok(canvas) = state.canvas.try_borrow() else {
        return;
    };
    if !canvas
        .editor
        .layers()
        .is_some_and(|l| l.base.same_storage(&s.last.pixels))
        || (canvas.editor.draft().is_none() && !canvas.editor.source_replaceable())
    {
        s.stop_timer(hwnd);
        slot.take();
        state.anim_active.set(false);
        drop(canvas);
        drop(slot);
        state.hit_region.borrow_mut().invalidate();
        let _ = InvalidateRect(Some(hwnd), None, false);
        return;
    }
    let shown = visible(hwnd, state, &canvas);
    let freeze = canvas.crop_mode
        || canvas.tool != crate::editor::Tool::Pan
        || state.inline_text.borrow().is_some();
    if freeze && s.control.playing {
        s.control.playing = false;
        s.cancel_seek();
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    if !shown {
        s.cancel_seek();
        s.hover = false;
        s.scrub = false;
    }
    let hold = held(state, &canvas);
    if hold {
        s.cancel_seek();
    }
    if !shown || freeze || hold || !s.control.playing || s.wanted.is_some() {
        s.stop_timer(hwnd);
    } else if s.timer.is_none() {
        let delay = s.control.speed.delay(s.last.delay_ms).max(10);
        let now = Instant::now();
        let frame = *s
            .frame_due
            .get_or_insert(now + Duration::from_millis(u64::from(delay)));
        let next = if s.badge > now {
            frame.min(s.badge)
        } else {
            frame
        };
        let wait = next
            .saturating_duration_since(now)
            .as_nanos()
            .div_ceil(1_000_000) as u32;
        if SetTimer(Some(hwnd), TIMER, wait.max(10), None) != 0 {
            s.timer = Some(next);
        } else {
            s.frame_due = None;
            s.control.playing = false;
        }
    }
}

pub(super) unsafe fn visibility_edge(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) {
    if (msg == WM_SHOWWINDOW && wp.0 == 0) || (msg == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize) {
        // A geometry owner may still hold Canvas while Windows dispatches this edge.
        if let Some(s) = state.anim_pin.borrow_mut().as_mut() {
            s.stop_timer(hwnd);
            s.cancel_seek();
            s.hover = false;
            s.scrub = false;
        }
    }
}
