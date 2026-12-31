//! Playback is window-owned; decode never runs on the message thread.
pub(super) use super::pin_anim_replay::Session;
use super::{pin_anim_replay::Replay, State};
use otter_core::anim_playback_model::Speed;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindowVisible, SetTimer, SIZE_MINIMIZED, WM_APP, WM_DESTROY, WM_NCDESTROY,
    WM_SHOWWINDOW, WM_SIZE, WM_TIMER,
};

pub(super) const COMPLETE: u32 = WM_APP + 0x701;
pub(super) const TIMER: usize = 0x701;
#[path = "pin_anim_lifecycle.rs"]
mod lifecycle;
pub(super) use lifecycle::{reconcile, replace};

pub(super) unsafe fn dispatch(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> bool {
    if matches!(msg, WM_DESTROY | WM_NCDESTROY) {
        state.anim_active.set(false);
        if let Some(mut s) = state.anim_pin.take() {
            s.stop_timer(hwnd);
        }
        return false;
    }
    if msg == COMPLETE {
        let current = state
            .anim_pin
            .borrow()
            .as_ref()
            .and_then(|s| s.worker.as_ref())
            .is_some_and(|worker| worker.id == wp.0);
        if current {
            deliver(hwnd, state);
        }
        return true;
    }
    lifecycle::visibility_edge(hwnd, state, msg, wp);
    if msg != WM_TIMER || wp.0 != TIMER {
        return false;
    }
    reconcile(hwnd, state);
    let advance = {
        let mut slot = state.anim_pin.borrow_mut();
        let Some(s) = slot.as_mut() else { return true };
        if s.timer.is_none_or(|at| Instant::now() < at) {
            return true;
        }
        s.disarm(hwnd);
        s.frame_due
            .filter(|at| Instant::now() >= *at)
            .map(|_| s.control.step(1))
    };
    if let Some(next) = advance {
        seek(hwnd, state, next, false);
    } else {
        let _ = InvalidateRect(Some(hwnd), None, false);
        reconcile(hwnd, state);
    }
    true
}

pub(super) unsafe fn update(hwnd: HWND, state: &State, playing: Option<bool>, rate: Option<Speed>) {
    if let Some(s) = state.anim_pin.borrow_mut().as_mut() {
        if let Some(playing) = playing.filter(|&playing| playing != s.control.playing) {
            s.control.playing = playing;
            s.cancel_seek();
        }
        if let Some(rate) = rate {
            s.control.speed = rate;
        }
        s.stop_timer(hwnd);
    }
    reconcile(hwnd, state);
    let _ = InvalidateRect(Some(hwnd), None, false);
}

pub(super) unsafe fn seek(hwnd: HWND, state: &State, index: usize, backwards: bool) {
    {
        let mut slot = state.anim_pin.borrow_mut();
        let Some(s) = slot.as_mut() else { return };
        s.stop_timer(hwnd);
        if s.wanted != Some((index, backwards)) {
            if let Some(worker) = &s.worker {
                worker.cancel();
            }
        }
        s.wanted = Some((index, backwards));
    }
    deliver(hwnd, state);
}

unsafe fn deliver(hwnd: HWND, state: &State) {
    reconcile(hwnd, state);
    let Ok(mut canvas) = state.canvas.try_borrow_mut() else {
        return;
    };
    let mut slot = state.anim_pin.borrow_mut();
    let Some(s) = slot.as_mut() else { return };
    if let Some((cancelled, result)) = s.worker.as_ref().and_then(Replay::take) {
        let requested = s.worker.take().map(|worker| worker.index);
        match result {
            _ if cancelled => {}
            Ok(window) if s.wanted.is_some() => s.window = window,
            Ok(_) => {}
            Err(error) if s.wanted.is_some_and(|(index, _)| Some(index) == requested) => {
                eprintln!("native-animation-replay: {error}");
                s.wanted = None;
                s.control.playing = false;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Err(_) => {}
        }
    }
    if let Some((index, backwards)) = s.wanted {
        if let Some(frame) = s.sequence.frame(index).or_else(|| {
            s.window
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, f)| f.clone())
        }) {
            if canvas.editor.replace_source(frame.pixels.clone()) {
                canvas.sync_raster_source();
                s.last = frame;
                s.control.index = index;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            s.wanted = None;
        } else if s.worker.is_none() {
            s.window.clear();
            match Replay::start(hwnd, s.sequence.clone(), index, backwards) {
                Ok(worker) => s.worker = Some(worker),
                Err(error) => {
                    eprintln!("native-animation-replay: {error}");
                    s.wanted = None;
                    s.control.playing = false;
                }
            }
        }
    }
    drop(slot);
    drop(canvas);
    reconcile(hwnd, state);
}
