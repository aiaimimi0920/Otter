//! A palette session owns its freshness evidence, background work and no-activate popup.
use super::{
    pin_palette_source::{self as source, Evidence, Source},
    pin_palette_spotlight::Mask,
    pin_palette_worker::{Ready, Worker},
    State,
};
use crate::color_format::Format;
use otter_core::pin_palette_layout::Hit;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, IsIconic, IsWindowVisible, KillTimer, SetTimer, ShowWindow, HMENU, MF_ENABLED,
    MF_GRAYED, MF_STRING, SW_HIDE, WM_DESTROY, WM_KEYDOWN, WM_NCDESTROY, WM_TIMER,
};

#[path = "pin_palette_dock_input.rs"]
mod input;
#[path = "pin_palette_dock_window.rs"]
mod popup;
pub(super) const COMMAND: usize = 0x2d60;
const TICK: usize = 0x2d61;

pub(super) struct Session {
    popup: Rc<popup::Window>,
    evidence: Evidence,
    retired: Arc<AtomicBool>,
    worker: Worker,
    bounds: [f32; 4],
    ready: RefCell<Option<Rc<Ready>>>,
    hovered: Cell<Option<usize>>,
    hovered_hit: Cell<Option<Hit>>,
    tracking: Cell<bool>,
    pressed: Cell<Option<(u32, Hit)>>,
    mask: RefCell<Option<Rc<Mask>>>,
    base: Cell<Option<usize>>,
    format: Cell<Format>,
}

fn session(state: &State) -> Option<Rc<Session>> {
    state.pin_palette.borrow().clone()
}

pub(super) fn opened(state: &State) -> bool {
    state.pin_palette.borrow().is_some()
}

#[cfg(test)]
pub(super) unsafe fn wait_for_popup(hwnd: HWND, state: &State) -> HWND {
    let entry = session(state).expect("palette session");
    entry.worker.wait_for_ready();
    tick(hwnd, state);
    let popup = entry.popup.hwnd.get();
    assert!(IsWindowVisible(popup).as_bool());
    popup
}

pub(super) unsafe fn append_menu(menu: HMENU, state: &State) -> Result<()> {
    let active = opened(state);
    let availability = if active || source::can_start(state) {
        MF_ENABLED
    } else {
        MF_GRAYED
    };
    let label = if active {
        "pin-palette-close"
    } else {
        "pin-palette-open"
    };
    AppendMenuW(
        menu,
        MF_STRING | availability,
        COMMAND,
        &HSTRING::from(crate::ui_text::text(label)),
    )
}

pub(super) unsafe fn toggle(hwnd: HWND, state: &State) -> Result<()> {
    if opened(state) {
        close(hwnd, state);
        return Ok(());
    }
    let Some((source, evidence)) = Source::capture(state) else {
        return Ok(());
    };
    let bounds = source.bounds;
    let worker = Worker::start(source)?;
    let window = popup::Window::new(hwnd)?;
    if SetTimer(Some(hwnd), TICK, 24, None) == 0 {
        let error = Error::from_win32();
        window.destroy();
        return Err(error);
    }
    let entry = Rc::new(Session {
        popup: window,
        evidence,
        retired: Arc::default(),
        worker,
        bounds,
        ready: RefCell::new(None),
        hovered: Cell::new(None),
        hovered_hit: Cell::new(None),
        tracking: Cell::new(false),
        pressed: Cell::new(None),
        mask: RefCell::new(None),
        base: Cell::new(Some(0)),
        format: Cell::new(Format::default()),
    });
    state.pin_palette.replace(Some(entry));
    super::pin_window::animation::stop(hwnd, state);
    Ok(())
}

pub(super) unsafe fn close(hwnd: HWND, state: &State) {
    if let Some(entry) = state.pin_palette.take() {
        entry.retired.store(true, Ordering::Release);
        let _ = KillTimer(Some(hwnd), TICK);
        entry.popup.destroy();
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(super) unsafe fn follow(hwnd: HWND, state: &State) {
    let Some(entry) = session(state) else {
        return;
    };
    if !entry.evidence.current(state) || state.group_hidden.get() || IsIconic(hwnd).as_bool() {
        close(hwnd, state);
        return;
    }
    if !IsWindowVisible(hwnd).as_bool() {
        input::reset_pointer(hwnd, &entry);
        let _ = ShowWindow(entry.popup.hwnd.get(), SW_HIDE);
        return;
    }
    let ready = entry.ready.borrow().clone();
    if let Some(ready) = ready {
        match entry.popup.follow(hwnd, ready.palette.swatches.len()) {
            Ok(true) => input::reset_pointer(hwnd, &entry),
            Ok(false) => {}
            Err(e) => {
                eprintln!("native-pin-palette: {e}");
                close(hwnd, state);
            }
        }
    }
}

unsafe fn tick(hwnd: HWND, state: &State) {
    let Some(entry) = session(state) else {
        return;
    };
    if !entry.evidence.current(state) || entry.popup.hwnd.get().is_invalid() {
        close(hwnd, state);
        return;
    }
    if let Some(ready) = entry.worker.take_ready() {
        match ready {
            Ok(Some(ready)) => {
                entry.ready.replace(Some(Rc::new(ready)));
            }
            Ok(None) => {
                state
                    .pin_palette_empty
                    .replace(Some(entry.evidence.clone()));
                close(hwnd, state);
                return;
            }
            Err(error) => {
                eprintln!("native-pin-palette: {error}");
                close(hwnd, state);
                return;
            }
        }
    }
    if let Some((index, mask)) = entry.worker.take_mask() {
        if entry.hovered.get() == Some(index) {
            match mask {
                Ok(mask) => {
                    entry
                        .mask
                        .replace(Some(Rc::new(Mask::new(mask, entry.bounds))));
                }
                Err(error) => eprintln!("native-pin-palette-spotlight: {error}"),
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
    follow(hwnd, state);
}

pub(super) fn spotlight(state: &State) -> Option<Rc<Mask>> {
    let entry = session(state)?;
    entry
        .evidence
        .current(state)
        .then(|| entry.mask.borrow().clone())
        .flatten()
}
pub(super) unsafe fn expire(hwnd: HWND, state: &State) {
    if session(state).is_some_and(|entry| !entry.evidence.current(state)) {
        close(hwnd, state);
    }
}

pub(super) unsafe fn key(hwnd: HWND, state: &State, wp: WPARAM, lp: LPARAM) -> bool {
    let Some(entry) = session(state) else {
        return false;
    };
    if GetKeyState(VK_CONTROL.0 as i32) < 0
        || GetKeyState(VK_MENU.0 as i32) < 0
        || state.file_dialog.get()
        || state.modals.blocked()
        || !GetCapture().is_invalid()
        || GetFocus() != hwnd
        || !entry.evidence.current(state)
    {
        return false;
    }
    match wp.0 {
        0x1b if lp.0 & (1 << 30) == 0 => {
            close(hwnd, state);
            true
        }
        0x09 if GetKeyState(VK_SHIFT.0 as i32) >= 0
            && entry.hovered.get().is_some()
            && input::under_pointer(&entry) =>
        {
            if lp.0 & (1 << 30) == 0 {
                entry.format.set(entry.format.get().next());
                entry.popup.invalidate();
            }
            true
        }
        _ => false,
    }
}

pub(super) unsafe fn observe(hwnd: HWND, state: &State, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    if !opened(state) {
        return false;
    }
    match msg {
        WM_TIMER if wp.0 == TICK => {
            tick(hwnd, state);
            true
        }
        WM_DESTROY | WM_NCDESTROY => {
            close(hwnd, state);
            false
        }
        WM_KEYDOWN => key(hwnd, state, wp, lp),
        _ => false,
    }
}
