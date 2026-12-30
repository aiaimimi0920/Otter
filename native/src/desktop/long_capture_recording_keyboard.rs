//! Recording-only Enter/Esc/C routing; consume unmodified key edges only, without recording text or changing source-window focus.
use super::*;
use windows::Win32::{System::LibraryLoader::GetModuleHandleW, UI::Input::KeyboardAndMouse::*};
pub(in crate::desktop::capture_input::long_capture_dialog) const MESSAGE: u32 = WM_APP + 0x5c2;
thread_local! {
    static DESTINATION: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static HELD: Cell<u8> = const { Cell::new(0) };
    static CONSUMED: Cell<u8> = const { Cell::new(0) };
    static PANORAMA: Cell<bool> = const {Cell::new(false)};
    static TOKEN: Cell<usize> = const { Cell::new(0) };
}
pub(super) struct Hook {
    hook: HHOOK,
    token: usize,
}
impl Hook {
    pub unsafe fn install(hwnd: HWND, panoramic: bool) -> Result<Self> {
        if DESTINATION.with(|value| !value.get().is_invalid()) {
            return Err(Error::from(E_UNEXPECTED));
        }
        let token = TOKEN
            .with(Cell::get)
            .checked_add(1)
            .ok_or_else(|| Error::from(E_UNEXPECTED))?;
        let hook = SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(callback),
            Some(GetModuleHandleW(None)?.into()),
            0,
        )?;
        TOKEN.with(|v| v.set(token));
        PANORAMA.with(|v| v.set(panoramic));
        HELD.with(|v| {
            v.set(
                u8::from(GetAsyncKeyState(13) < 0)
                    | (u8::from(GetAsyncKeyState(27) < 0) << 1)
                    | (u8::from(GetAsyncKeyState(67) < 0) << 2),
            )
        });
        CONSUMED.with(|v| v.set(0));
        DESTINATION.with(|v| v.set(hwnd));
        Ok(Self { hook, token })
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        if TOKEN.with(Cell::get) == self.token {
            DESTINATION.with(|v| v.set(HWND::default()));
            HELD.with(|v| v.set(0));
            CONSUMED.with(|v| v.set(0));
        }
        unsafe {
            let _ = UnhookWindowsHookEx(self.hook);
        }
    }
}
unsafe extern "system" fn callback(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = std::panic::catch_unwind(|| {
        if code != HC_ACTION as i32 || lp.0 == 0 {
            return false;
        }
        let key = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if key.flags.contains(LLKHF_INJECTED) || !matches!(key.vkCode, 13 | 27 | 67) {
            return false;
        }
        let modifiers = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)
            && [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                .any(|k| GetAsyncKeyState(k.0 as i32) < 0);
        route(key.vkCode, wp.0 as u32, modifiers)
    })
    .unwrap_or(false);
    if handled {
        LRESULT(1)
    } else {
        CallNextHookEx(None, code, wp, lp)
    }
}
unsafe fn route(key: u32, message: u32, modifiers: bool) -> bool {
    route_for(key, message, modifiers, GetForegroundWindow())
}

// A pin may have been created by Ctrl+1 after the picker guard was released.
// Its normal key handler owns draft cancellation and closing the selected pin.
unsafe fn document_foreground(foreground: HWND) -> bool {
    let root = GetAncestor(foreground, GA_ROOT);
    !root.is_invalid()
        && GetWindowThreadProcessId(root, None)
            == windows::Win32::System::Threading::GetCurrentThreadId()
        && GetClassLongPtrW(root, GCLP_WNDPROC)
            == crate::desktop::procedure::window_proc as *const () as usize
}

unsafe fn route_for(key: u32, message: u32, modifiers: bool, foreground: HWND) -> bool {
    let bit = match key {
        13 => 1,
        27 => 2,
        67 if PANORAMA.with(Cell::get) => 4,
        _ => return false,
    };
    let hwnd = DESTINATION.with(Cell::get);
    if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() {
        return false;
    }
    let held = HELD.with(Cell::get);
    let consumed = CONSUMED.with(Cell::get);
    if matches!(message, WM_KEYUP | WM_SYSKEYUP) {
        HELD.with(|v| v.set(held & !bit));
        CONSUMED.with(|v| v.set(consumed & !bit));
        return consumed & bit != 0;
    }
    if !matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        return false;
    }
    HELD.with(|v| v.set(held | bit));
    if held & bit != 0 {
        return consumed & bit != 0;
    }
    if modifiers
        || crate::desktop::capture_input::finish_route::suspended(hwnd)
        || (matches!(key, 27 | 67) && document_foreground(foreground))
    {
        return false;
    }
    if PostMessageW(
        Some(hwnd),
        MESSAGE,
        WPARAM(TOKEN.with(Cell::get)),
        LPARAM(key as isize),
    )
    .is_err()
    {
        return false;
    }
    CONSUMED.with(|v| v.set(consumed | bit));
    true
}
pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn dispatch(
    hwnd: HWND,
    input: &Input,
    message: &MSG,
) -> bool {
    if message.message != MESSAGE || message.hwnd != hwnd {
        return false;
    }
    if DESTINATION.with(Cell::get) == hwnd
        && TOKEN.with(Cell::get) == message.wParam.0
        && !crate::desktop::capture_input::finish_route::suspended(hwnd)
    {
        match message.lParam.0 {
            13 => finish::request(hwnd, input),
            27 if !document_foreground(GetForegroundWindow()) => {
                if input.recording.trim.end(true) {
                    refresh(hwnd);
                } else {
                    close(hwnd, input);
                }
            }
            67 if input.recording.has_panoramic()
                && !document_foreground(GetForegroundWindow()) =>
            {
                sidecar_ui::handle_command(
                    hwnd,
                    input,
                    if input.recording.trim.active.get() {
                        sidecar_ui::VIEW as usize
                    } else {
                        sidecar_ui::TRIM as usize
                    },
                );
            }
            _ => {}
        }
    }
    true
}
#[cfg(test)]
pub(super) unsafe fn dispatch_fixture(hwnd: HWND, input: &Input, key: isize) {
    DESTINATION.with(|v| v.set(hwnd));
    let msg = MSG {
        hwnd,
        message: MESSAGE,
        wParam: WPARAM(TOKEN.with(Cell::get)),
        lParam: LPARAM(key),
        ..Default::default()
    };
    let handled = dispatch(hwnd, input, &msg);
    DESTINATION.with(|v| v.set(HWND::default()));
    assert!(handled);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focused_pin_owns_escape_even_if_repeat_arrives_after_pin_closes() {
        use crate::desktop::{self, workspace_window_fixture as fixture};
        fixture::with_private_input_desktop(|| unsafe {
            let _com = desktop::Apartment::new().unwrap();
            let dialog = desktop::Window(
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let _hook = Hook::install(dialog.0, false).unwrap();
            let instance = fixture::register();
            let state = Box::new(
                desktop::State::new(
                    Some(Image {
                        width: 4,
                        height: 4,
                        pixels: [10u8, 20, 30, 255].repeat(16).into(),
                    }),
                    true,
                )
                .unwrap(),
            );
            let mut pin = desktop::Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("Otter.Native.Workspace"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    160,
                    120,
                    None,
                    None,
                    Some(instance),
                    Some((&*state as *const desktop::State).cast()),
                )
                .unwrap(),
            );
            SetKeyboardState(&[0; 256]).unwrap();
            assert!(!route_for(27, WM_KEYDOWN, false, pin.0));
            SendMessageW(pin.0, WM_KEYDOWN, Some(WPARAM(27)), None);
            assert!(!IsWindow(Some(pin.0)).as_bool());
            pin.0 = HWND::default();
            assert!(!route_for(27, WM_KEYDOWN, false, HWND::default()));
            assert!(!route_for(27, WM_KEYUP, false, HWND::default()));
            // The last document posts WM_QUIT even with an independent panel.
            // PeekMessage returns it regardless of the requested message range.
            let mut quit = MSG::default();
            assert!(PeekMessageW(&mut quit, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool());
            assert_eq!((quit.message, quit.wParam.0), (WM_QUIT, 0));
            assert!(!PeekMessageW(
                &mut MSG::default(),
                Some(dialog.0),
                MESSAGE,
                MESSAGE,
                PM_REMOVE
            )
            .as_bool());
            assert!(route_for(27, WM_KEYDOWN, false, HWND::default()));
            assert!(route_for(27, WM_KEYUP, false, HWND::default()));
            let mut cancel = MSG::default();
            assert!(
                PeekMessageW(&mut cancel, Some(dialog.0), MESSAGE, MESSAGE, PM_REMOVE).as_bool()
            );
            assert_eq!((cancel.message, cancel.lParam.0), (MESSAGE, 27));
        });
    }
    #[test]
    fn only_bare_recording_keys_queue_one_edge_and_cleanup_stops_routing() {
        unsafe {
            let window = crate::desktop::Window(
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("keys"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let hook = Hook::install(window.0, true).unwrap();
            let picker = std::rc::Rc::new(Cell::new(true));
            let registration = crate::desktop::capture_input::finish_route::Registration::new(
                window.0,
                picker.clone(),
            )
            .unwrap();
            registration.detach();
            for key in [13, 27, 67] {
                assert!(!route(key, WM_KEYDOWN, false));
                assert!(!route(key, WM_KEYUP, false));
            }
            picker.set(false);
            assert!(!route(13, WM_KEYDOWN, true));
            assert!(!route(13, WM_KEYDOWN, false));
            assert!(!route(13, WM_KEYUP, false));
            assert!(!route(65, WM_KEYDOWN, false));
            assert!(!route(67, WM_KEYDOWN, true));
            assert!(!route(67, WM_KEYUP, false));
            for key in [13, 27, 67] {
                assert!(route(key, WM_KEYDOWN, false));
                assert!(route(key, WM_KEYDOWN, false));
                assert!(route(key, WM_KEYDOWN, true));
                let mut message = MSG::default();
                assert!(
                    PeekMessageW(&mut message, Some(window.0), MESSAGE, MESSAGE, PM_REMOVE)
                        .as_bool()
                );
                assert_eq!(message.lParam.0, key as isize);
                assert!(
                    !PeekMessageW(&mut message, Some(window.0), MESSAGE, MESSAGE, PM_REMOVE)
                        .as_bool()
                );
                assert!(route(key, WM_KEYUP, false));
            }
            drop(hook);
            assert!(!route(13, WM_KEYDOWN, false));
        }
    }
}
