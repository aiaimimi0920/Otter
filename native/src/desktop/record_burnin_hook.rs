//! Read-only session `WH_MOUSE_LL` + `WH_KEYBOARD_LL` burn-in observer.
//! `0` hooks at idle; revokes token before `UnhookWindowsHookEx`; `SafeShortcut` drops typing at entry.
use super::*;
use otter_core::record_burnin_model::{Modifiers, RippleButton, SafeShortcut};
use std::{
    cell::{Cell, RefCell},
    marker::PhantomData,
    rc::Rc,
};
use windows::Win32::{
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64},
    UI::Input::KeyboardAndMouse::*,
};

pub(super) const MSG_HOTKEY_FOLLOW: u32 = WM_APP + 0x378;
pub(super) const MSG_HOTKEY_STOP: u32 = WM_APP + 0x37A;
pub(super) const MSG_HOTKEY_PAUSE: u32 = WM_APP + 0x37B;

#[path = "record_burnin_bus.rs"]
mod bus;
pub(super) use bus::BurninBus;

thread_local! {
    static TOKEN: Cell<usize> = const { Cell::new(0) };
    static NEXT_TOKEN: Cell<usize> = const { Cell::new(1) };
    static HUD: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static BUS: RefCell<Option<Arc<BurninBus>>> = const { RefCell::new(None) };
    static HOTKEY_DOWN: Cell<u8> = const { Cell::new(0) };
}

pub(super) struct BurninHook {
    token: usize,
    mouse: HHOOK,
    keyboard: HHOOK,
    _thread: PhantomData<Rc<()>>,
}

impl BurninHook {
    pub(super) unsafe fn install(hud: HWND, bus: Arc<BurninBus>) -> Result<Self> {
        if !IsWindow(Some(hud)).as_bool() || TOKEN.with(Cell::get) != 0 {
            return Err(Error::from(E_UNEXPECTED));
        }
        let token = NEXT_TOKEN.with(|n| {
            let cur = n.get();
            n.set(cur.wrapping_add(1).max(1));
            cur
        });
        let module = GetModuleHandleW(None)?;
        HUD.with(|h| h.set(hud));
        BUS.with(|b| *b.borrow_mut() = Some(bus));
        TOKEN.with(|t| t.set(token));
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), Some(module.into()), 0)
            .inspect_err(|_| revoke_thread_state())?;
        let keyboard =
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), Some(module.into()), 0) {
                Ok(h) => h,
                Err(e) => {
                    revoke_thread_state();
                    let _ = UnhookWindowsHookEx(mouse);
                    return Err(e);
                }
            };
        Ok(Self {
            token,
            mouse,
            keyboard,
            _thread: PhantomData,
        })
    }
}

fn revoke_thread_state() {
    TOKEN.with(|t| t.set(0));
    HOTKEY_DOWN.with(|keys| keys.set(0));
    HUD.with(|h| h.set(HWND::default()));
    BUS.with(|b| *b.borrow_mut() = None);
}

impl Drop for BurninHook {
    fn drop(&mut self) {
        // Revoke callback-visible token BEFORE unhooking to guarantee zero post-drop events.
        if TOKEN.with(Cell::get) == self.token {
            revoke_thread_state();
        }
        unsafe {
            let _ = UnhookWindowsHookEx(self.keyboard);
            let _ = UnhookWindowsHookEx(self.mouse);
        }
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lp.0 != 0 && TOKEN.with(Cell::get) != 0 {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let data = &*(lp.0 as *const MSLLHOOKSTRUCT);
            if data.flags & 3 != 0 {
                return;
            }
            let msg = wp.0 as u32;
            BUS.with(|b| {
                let Some(bus) = b.borrow().as_ref().cloned() else {
                    return;
                };
                if bus.paused.load(Ordering::Acquire) {
                    return;
                }
                let Some((wx, wy)) = bus.gesture_coords(data.pt) else {
                    return;
                };
                let now = GetTickCount64();
                let btn = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => Some(RippleButton::Left),
                    WM_RBUTTONDOWN | WM_RBUTTONUP => Some(RippleButton::Right),
                    WM_MBUTTONDOWN | WM_MBUTTONUP => Some(RippleButton::Middle),
                    _ => None,
                };
                if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                    if bus.ripples_enabled.load(Ordering::Acquire)
                        && bus.contains(data.pt)
                        && !bus.is_excluded_point(data.pt)
                    {
                        if let (Some(btn), Ok(mut st)) = (btn, bus.state.lock()) {
                            st.push_click(wx, wy, btn, now);
                        }
                    }
                } else if matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP) {
                    if let (Some(btn), Ok(mut st)) = (btn, bus.state.lock()) {
                        st.release_button(btn, now);
                    }
                } else if msg == WM_MOUSEMOVE {
                    if let Ok(mut st) = bus.state.lock() {
                        st.update_cursor(wx, wy);
                    }
                }
            });
        }));
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn key_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut swallow_hotkey = false;
    if code == HC_ACTION as i32
        && lp.0 != 0
        && TOKEN.with(Cell::get) != 0
        && matches!(
            wp.0 as u32,
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
        )
    {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let data = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            if data.flags.0 & (LLKHF_INJECTED.0 | 0x0000_0002) != 0 {
                return;
            }
            let vk = data.vkCode as u16;
            let bit = match vk {
                0x53 => 1,
                0x50 => 2,
                0x46 => 4,
                _ => 0,
            };
            if matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP) {
                swallow_hotkey =
                    HOTKEY_DOWN.with(|keys| keys.replace(keys.get() & !bit)) & bit != 0;
                return;
            }
            if HOTKEY_DOWN.with(Cell::get) & bit != 0 {
                swallow_hotkey = true;
                return;
            }
            // AltGr can arrive as Ctrl+RightAlt and is used to type printable text.
            if GetAsyncKeyState(VK_RMENU.0 as i32) < 0 {
                return;
            }
            let mods = Modifiers {
                ctrl: GetAsyncKeyState(VK_CONTROL.0 as i32) < 0,
                shift: GetAsyncKeyState(VK_SHIFT.0 as i32) < 0,
                alt: GetAsyncKeyState(VK_MENU.0 as i32) < 0
                    || (data.flags.0 & LLKHF_ALTDOWN.0) != 0,
                win: GetAsyncKeyState(VK_LWIN.0 as i32) < 0
                    || GetAsyncKeyState(VK_RWIN.0 as i32) < 0,
            };
            if mods.alt && !mods.ctrl && !mods.shift && !mods.win && bit != 0 {
                if bit == 4
                    && !BUS.with(|b| {
                        b.borrow()
                            .as_ref()
                            .is_some_and(|bus| bus.follow_hotkey.load(Ordering::Acquire))
                    })
                {
                    return;
                }
                let hud = HUD.with(Cell::get);
                if !hud.is_invalid() {
                    let msg = match vk {
                        0x53 => MSG_HOTKEY_STOP,
                        0x50 => MSG_HOTKEY_PAUSE,
                        _ => MSG_HOTKEY_FOLLOW,
                    };
                    swallow_hotkey = PostMessageW(Some(hud), msg, WPARAM(0), LPARAM(0)).is_ok();
                }
                if swallow_hotkey {
                    HOTKEY_DOWN.with(|keys| keys.set(keys.get() | bit));
                }
                return;
            }
            let Some(chord) = SafeShortcut::classify(vk, mods) else {
                return;
            };
            BUS.with(|b| {
                if let Some(bus) = b.borrow().as_ref() {
                    if !bus.paused.load(Ordering::Acquire)
                        && bus.keycast_enabled.load(Ordering::Acquire)
                    {
                        if let Ok(mut st) = bus.state.lock() {
                            st.push_shortcut(chord, GetTickCount64());
                        }
                    }
                }
            });
        }));
    }
    let forwarded = CallNextHookEx(None, code, wp, lp);
    if swallow_hotkey {
        LRESULT(1)
    } else {
        forwarded
    }
}
