//! Graphite Loom authorization & Art ID input; validates drafts on confirmation and zeroes secrets.
use crate::desktop::modal_shell::{self, controls::Style};
use crate::win_prelude::windowsandmessaging::*;
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

#[path = "device_authorization_dialog_template.rs"]
mod layout;

const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;

struct Input<'a> {
    initial: &'a str,
    result: Option<String>,
    art: bool,
    password: zeroize::Zeroizing<String>,
}

pub(super) unsafe fn show(
    owner: HWND,
    initial: &str,
) -> Option<(String, zeroize::Zeroizing<String>)> {
    show_input(owner, initial, false)
}

pub(super) unsafe fn show_art(owner: HWND) -> Option<String> {
    show_input(owner, "", true).map(|(value, _)| value)
}

unsafe fn show_input(
    owner: HWND,
    initial: &str,
    art: bool,
) -> Option<(String, zeroize::Zeroizing<String>)> {
    let template = layout::template(art);
    let mut input = Input {
        initial,
        result: None,
        art,
        password: zeroize::Zeroizing::new(String::new()),
    };
    if DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&mut input as *mut _ as isize),
    ) == -1
    {
        eprintln!(
            "Authorization dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    input.result.map(|value| (value, input.password))
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let ptr = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input<'_>;
    let art_flag = !ptr.is_null() && (*ptr).art;
    if let Some(r) = modal_shell::handle_chrome(
        hwnd,
        message,
        wp,
        lp,
        layout::cards(art_flag),
        Some(layout::footer_y(art_flag)),
    ) {
        if message == WM_CTLCOLORSTATIC {
            modal_shell::controls::danger_label(hwnd, wp, lp, 103);
        }
        return r;
    }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lp.0);
        let input = &*(lp.0 as *const Input<'_>);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        if crate::desktop::strip_theme::modeless::attach(hwnd)
            .and_then(|_| modal_shell::install(hwnd, &[101, 102], &[], &[1, 2]))
            .is_err()
        {
            let _ = EndDialog(hwnd, -1);
            return 0;
        }
        if let Ok(edit) = GetDlgItem(Some(hwnd), 102) {
            let _ = ShowWindow(edit, if input.art { SW_HIDE } else { SW_SHOW });
            SendMessageW(edit, 0x00C5, Some(WPARAM(256)), Some(LPARAM(0)));
        }
        if let Ok(label) = GetDlgItem(Some(hwnd), 202) {
            let _ = ShowWindow(label, if input.art { SW_HIDE } else { SW_SHOW });
        }
        let _ = SetDlgItemTextW(hwnd, 101, &HSTRING::from(input.initial));
        if let Ok(edit) = GetDlgItem(Some(hwnd), 101) {
            SendMessageW(
                edit,
                0x00C5,
                Some(WPARAM(if input.art { 256 } else { 2048 })),
                Some(LPARAM(0)),
            );
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(edit));
        }
        place(hwnd);
        return 0;
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), 0);
        return 0;
    }
    if message == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let style = if item.CtlID == IDOK.0 as u32 {
            Style::Primary
        } else {
            Style::Ghost
        };
        modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
        return 1;
    }
    if message == WM_CLOSE || (message == WM_COMMAND && wp.0 & 0xffff == IDCANCEL.0 as usize) {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if message != WM_COMMAND || wp.0 & 0xffff != IDOK.0 as usize || ptr.is_null() {
        return 0;
    }
    let input = &mut *ptr;
    let mut buffer = [0u16; 2050];
    let count = GetDlgItemTextW(hwnd, 101, &mut buffer) as usize;
    let value = String::from_utf16_lossy(&buffer[..count]);
    let validated = if input.art {
        crate::live_relay_viewer_identity::identifier(&value).then_some(value.clone())
    } else {
        crate::device_session_attempt::canonical_origin(&value).ok()
    };
    if let Some(origin) = validated {
        if !input.art {
            let mut secret = zeroize::Zeroizing::new([0u16; 257]);
            let count = GetDlgItemTextW(hwnd, 102, &mut *secret) as usize;
            input.password = zeroize::Zeroizing::new(String::from_utf16_lossy(&secret[..count]));
        }
        input.result = Some(origin);
        let _ = EndDialog(hwnd, 1);
    } else {
        let _ = SetDlgItemTextW(
            hwnd,
            103,
            &HSTRING::from(if input.art {
                crate::ui_text::text("device-dialog-art-invalid")
            } else {
                crate::ui_text::text("device-dialog-endpoint-invalid")
            }),
        );
    }
    1
}

unsafe fn place(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::*;
    let Ok(owner) = GetWindow(hwnd, GW_OWNER) else {
        return;
    };
    let (mut parent, mut window) = (RECT::default(), RECT::default());
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetWindowRect(owner, &mut parent).is_err()
        || GetWindowRect(hwnd, &mut window).is_err()
        || !GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .as_bool()
    {
        return;
    }
    let work = monitor.rcWork;
    let width = window.right - window.left;
    let height = window.bottom - window.top;
    let x = (parent.left + (parent.right - parent.left - width) / 2)
        .clamp(work.left, (work.right - width).max(work.left));
    let y = (parent.top + (parent.bottom - parent.top - height) / 2)
        .clamp(work.top, (work.bottom - height).max(work.top));
    let _ = SetWindowPos(
        hwnd,
        None,
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn styled_connection_preserves_edit_focus_password_and_enter_validation() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            for art in [false, true] {
                use crate::desktop::{modal_bitmap_fixture, strip_theme, Window};
                let _language = modal_bitmap_fixture::access_language();
                let owner = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    windows::core::w!("STATIC"),
                    None,
                    WS_POPUP,
                    300,
                    200,
                    400,
                    300,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let owner_guard = Window(owner);
                let mut input = Input {
                    initial: if art { "bad id!" } else { "invalid" },
                    result: None,
                    art,
                    password: zeroize::Zeroizing::new(String::new()),
                };
                let template = layout::template(art);
                let hwnd = CreateDialogIndirectParamW(
                    None,
                    template.as_ptr().cast(),
                    Some(owner),
                    Some(procedure),
                    LPARAM(&mut input as *mut _ as isize),
                )
                .unwrap();
                let guard = Window(hwnd);
                let edit = GetDlgItem(Some(hwnd), 101).unwrap();
                if !art {
                    modal_bitmap_fixture::print(hwnd, "device-authorization");
                    SetDlgItemTextW(hwnd, 102, windows::core::w!("123456")).unwrap();
                }
                assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0, 0);
                for id in [1, 2] {
                    let button = GetDlgItem(Some(hwnd), id).unwrap();
                    assert_eq!(
                        GetWindowLongW(button, GWL_STYLE) as u32 & BS_TYPEMASK as u32,
                        BS_OWNERDRAW as u32
                    );
                }
                assert!(
                    GetWindowLongW(GetDlgItem(Some(hwnd), 102).unwrap(), GWL_STYLE) as u32
                        & ES_PASSWORD as u32
                        != 0
                );
                let _ = ShowWindow(hwnd, SW_SHOW);
                windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(edit)).unwrap();
                assert!(IsDialogMessageW(
                    hwnd,
                    &MSG {
                        hwnd: edit,
                        message: WM_KEYDOWN,
                        wParam: WPARAM(13),
                        ..Default::default()
                    }
                )
                .as_bool());
                assert!(input.result.is_none());
                let error = GetDlgItem(Some(hwnd), 103).unwrap();
                assert!(GetWindowTextLengthW(error) > 0);
                let bounds = |child| {
                    let mut r = RECT::default();
                    GetWindowRect(child, &mut r).unwrap();
                    r
                };
                assert!(bounds(edit).bottom <= bounds(error).top);
                if !art {
                    assert!(
                        bounds(error).bottom <= bounds(GetDlgItem(Some(hwnd), 102).unwrap()).top
                    );
                }
                modal_bitmap_fixture::dialog_pair(
                    hwnd,
                    if art {
                        "art-id-invalid"
                    } else {
                        "device-invalid"
                    },
                );
                assert_eq!(
                    windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
                    edit
                );
                assert_eq!(GetWindowTextLengthW(edit) as usize, input.initial.len());
                let mut affinity = 0;
                GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
                assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
                let password = GetDlgItem(Some(hwnd), 102).unwrap();
                assert_eq!(IsWindowVisible(password).as_bool(), !art);
                assert_eq!(GetWindowTextLengthW(password), if art { 0 } else { 6 });
                assert!(input.result.is_none() && input.password.is_empty());
                drop(guard);
                drop(owner_guard);
                assert!(!IsWindow(Some(hwnd)).as_bool() && !IsWindow(Some(owner)).as_bool());
                assert!(!strip_theme::modeless::tracks(hwnd));
            }
        });
    }
}
