//! Window procedures never call business code; pass messages to outer cascade controllers to avoid editing-model reentry.
use super::*;
use windows::Win32::UI::WindowsAndMessaging as wm;
fn push(data: &Data, event: Event) {
    if data.failed.get() {
        return;
    }
    let mut events = data.events.borrow_mut();
    if matches!(event, Event::Move(..)) && matches!(events.back(), Some(Event::Move(..))) {
        events.pop_back();
    }
    if events.len() >= 64 {
        events.clear();
        data.failed.set(true); // Cancel on input overload; never continue truncated click sequences.
    } else {
        events.push_back(event);
    }
}
pub(super) unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    pointer: usize,
) -> LRESULT {
    let data = &*(pointer as *const Data);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let x = lp.0 as i16 as i32;
        let y = (lp.0 >> 16) as i16 as i32;
        match msg {
            WM_GETOBJECT if lp.0 == windows::Win32::UI::Accessibility::UiaRootObjectId as isize => {
                // Release RefCell borrows before UIA calls; system calls may reenter window destruction.
                let provider = accessibility::provider(data, hwnd);
                if let Some(provider) = provider {
                    windows::Win32::UI::Accessibility::UiaReturnRawElementProvider(
                        hwnd, wp, lp, &provider,
                    )
                } else {
                    LRESULT(0)
                }
            }
            WM_PAINT => {
                draw::paint(hwnd, data);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                push(data, Event::Move(x, y));
                LRESULT(0)
            }
            wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => {
                push(data, Event::Down(x, y));
                LRESULT(0)
            }
            wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => LRESULT(0),
            WM_LBUTTONUP => {
                push(data, Event::Up(x, y));
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                push(data, Event::WheelAt((wp.0 >> 16) as i16, x, y));
                LRESULT(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                push(data, Event::Key(wp.0 as u32));
                LRESULT(0)
            }
            WM_CANCELMODE | WM_CAPTURECHANGED | WM_CLOSE => {
                push(data, Event::Cancel);
                LRESULT(0)
            }
            WM_DPICHANGED => {
                push(data, Event::Dpi);
                LRESULT(0)
            }
            WM_WINDOWPOSCHANGED => {
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                if !data.destroyed.get() && !IsWindowVisible(hwnd).as_bool() {
                    data.end_tray_popup(hwnd);
                }
                result
            }
            WM_NCDESTROY => {
                data.destroyed.set(true);
                data.accessibility.revoke();
                data.provider.borrow_mut().take();
                windows::Win32::UI::Accessibility::UiaReturnRawElementProvider(
                    hwnd,
                    WPARAM(0),
                    LPARAM(0),
                    None,
                );
                // Wake menu loops that may be dispatching destruction notices inside GetMessage; pass no raw pointers.
                let _ = PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0));
                push(data, Event::Cancel);
                let _ = RemoveWindowSubclass(hwnd, Some(procedure), ID);
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                data.end_tray_popup(hwnd);
                result
            }
            _ => DefSubclassProc(hwnd, msg, wp, lp),
        }
    }))
    .unwrap_or_else(|_| {
        data.failed.set(true);
        LRESULT(0)
    })
}
