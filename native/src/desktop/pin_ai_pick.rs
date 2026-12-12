//! One explicit click in the modal session. No screen read, polling of global
//! input, hooks or tracking after the gesture. The panel resolves membership.
use super::*;
use std::{cell::Cell, rc::Rc};
use windows::Win32::{
    Graphics::Gdi::{ClientToScreen, PtInRect},
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

#[derive(Default)]
struct Route {
    dialog: Cell<Option<HWND>>,
    active: Cell<bool>,
    pressed: Cell<bool>,
    result: Cell<Option<Option<HWND>>>,
}

#[derive(Default)]
pub(super) struct Picker(Rc<Route>);

impl Picker {
    pub(super) unsafe fn begin(&self, hwnd: HWND) -> bool {
        if self.0.active.get() || !GetCapture().is_invalid() {
            return false;
        }
        if self.0.dialog.get().is_none() {
            let ptr = Rc::into_raw(self.0.clone());
            if !SetWindowSubclass(hwnd, Some(procedure), 1, ptr as usize).as_bool() {
                drop(Rc::from_raw(ptr));
                return false;
            }
            self.0.dialog.set(Some(hwnd));
        }
        if self.0.dialog.get() != Some(hwnd) {
            return false;
        }
        self.0.result.take();
        self.0.pressed.set(false);
        let _ = SetCapture(hwnd);
        self.0.active.set(GetCapture() == hwnd);
        self.0.active.get()
    }

    pub(super) fn active(&self) -> bool {
        self.0.active.get()
    }

    pub(super) fn take(&self) -> Option<Option<HWND>> {
        self.0.result.take()
    }

    pub(super) fn cancel(&self) {
        self.0.finish(None);
        self.0.result.take();
    }
}

impl Route {
    fn finish(&self, result: Option<HWND>) {
        if !self.active.replace(false) {
            return;
        }
        self.result.set(Some(result));
        unsafe {
            if self.dialog.get() == Some(GetCapture()) {
                let _ = ReleaseCapture();
            }
        }
    }
}

unsafe fn hit(dialog: HWND, lp: LPARAM) -> Option<HWND> {
    let mut point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if !ClientToScreen(dialog, &mut point).as_bool() {
        return None;
    }
    // WindowFromPoint can look through a disabled owner.
    let mut r = RECT::default();
    let owner = GetWindow(dialog, GW_OWNER).ok()?;
    for window in [owner, dialog] {
        GetWindowRect(window, &mut r).ok()?;
        if PtInRect(&r, point).as_bool() {
            return None;
        }
    }
    let target = GetAncestor(WindowFromPoint(point), GA_ROOT);
    (!target.is_invalid()).then_some(target)
}

unsafe extern "system" fn procedure(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let ptr = data as *const Route;
    let route = &*ptr;
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(procedure), id);
        route.finish(None);
        route.dialog.set(None);
        drop(Rc::from_raw(ptr));
    } else if route.active.get() {
        match msg {
            WM_CANCELMODE | WM_CAPTURECHANGED => route.finish(None),
            WM_RBUTTONDOWN => {
                route.finish(None);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                route.pressed.set(true);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if route.pressed.get() && GetCapture() == h {
                    route.finish(hit(h, l));
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE | WM_SETCURSOR => {
                if let Ok(cursor) = LoadCursorW(None, IDC_CROSS) {
                    let _ = SetCursor(Some(cursor));
                }
                return LRESULT(1);
            }
            _ => {}
        }
    }
    DefSubclassProc(h, msg, w, l)
}
