//! Owner-thread subclass on the future picker's top-level HWND. Register before
//! exposing a choice token; never wait for the UI thread from the GPU worker.
use super::{BeforeChoice, Watch};
use std::{cell::Cell, rc::Rc};
use windows::Win32::{
    Devices::Display::GUID_DEVINTERFACE_MONITOR,
    Foundation::*,
    System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
    UI::{Shell::*, WindowsAndMessaging::*},
};
struct State {
    watch: Watch,
    notification: Cell<Option<HDEVNOTIFY>>,
}
impl State {
    fn retire(&self) {
        self.watch.invalidate();
        if let Some(n) = self.notification.take() {
            unsafe {
                let _ = UnregisterDeviceNotification(n);
            }
        }
    }
}
pub struct Observation {
    hwnd: HWND,
    state: Rc<State>,
}
impl Observation {
    pub(super) fn attach(hwnd: HWND) -> Option<(Self, BeforeChoice)> {
        unsafe {
            let mut pid = 0;
            if hwnd.is_invalid()
                || GetWindowThreadProcessId(hwnd, Some(&mut pid)) != GetCurrentThreadId()
                || pid != GetCurrentProcessId()
                || GetAncestor(hwnd, GA_ROOT) != hwnd
                || GetParent(hwnd).ok() == Some(HWND_MESSAGE)
            {
                return None;
            }
            let (watch, before) = Watch::begin();
            let state = Rc::new(State {
                watch,
                notification: Cell::new(None),
            });
            // The subclass owns one reference until successfully removed or
            // WM_NCDESTROY. Never dereference a reclaimed HWND's user data.
            let raw = Rc::into_raw(state.clone());
            if !SetWindowSubclass(hwnd, Some(dispatch), raw as usize, raw as usize).as_bool() {
                drop(Rc::from_raw(raw));
                return None;
            }
            let owner = Self { hwnd, state };
            let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
                dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
                dbcc_classguid: GUID_DEVINTERFACE_MONITOR,
                ..Default::default()
            };
            let n = RegisterDeviceNotificationW(
                HANDLE(hwnd.0),
                (&raw const filter).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
            .ok()?;
            owner.state.notification.set(Some(n));
            if !before.0.load(std::sync::atomic::Ordering::Acquire) {
                return None;
            }
            Some((owner, before))
        }
    }
}
unsafe fn detach(hwnd: HWND, id: usize) {
    if RemoveWindowSubclass(hwnd, Some(dispatch), id).as_bool() {
        drop(Rc::from_raw(id as *const State));
    }
}
unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let p = data as *const State;
    Rc::increment_strong_count(p);
    let guard = Rc::from_raw(p);
    guard.watch.message(msg);
    if msg == WM_NCDESTROY {
        guard.retire();
        detach(hwnd, id);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
impl Drop for Observation {
    fn drop(&mut self) {
        self.state.retire();
        unsafe {
            detach(self.hwnd, Rc::as_ptr(&self.state) as usize);
        }
    }
}
