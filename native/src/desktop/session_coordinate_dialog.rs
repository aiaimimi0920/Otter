//! Empty, bounded legacy inputs. Never infer the original coordinate space from current monitors.
use crate::desktop::{
    modal_shell::{self, controls::Style},
    shape_dialog::form::Form::Legacy,
    strip_theme::modeless,
};
use crate::session_placement::Space;
#[cfg(test)]
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateDialogIndirectParamW, GetWindowRect, GetWindowTextLengthW, IsWindow, SetDlgItemTextW,
    ShowWindow, SW_SHOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DialogBoxIndirectParamW, EndDialog, GetDlgItem, GetDlgItemTextW, GetWindowLongPtrW,
    SendMessageW, SetWindowLongPtrW, DM_SETDEFID, EN_CHANGE, IDCANCEL, IDOK, WINDOW_LONG_PTR_INDEX,
    WM_CLOSE, WM_COMMAND, WM_DRAWITEM, WM_INITDIALOG, WM_NCDESTROY,
};

const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;
const FIELDS: [i32; 3] = [101, 102, 103];

#[derive(Default)]
struct Input {
    result: Option<Space>,
    invalid: [bool; 3],
}

pub(super) unsafe fn show(owner: HWND) -> Option<Space> {
    let mut input = Input::default();
    let template = Legacy.template();
    if DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&mut input as *mut _ as isize),
    ) == -1
    {
        eprintln!(
            "Session coordinate dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    input.result
}

fn parse(x: &str, y: &str, scale: &str) -> Result<Space, [bool; 3]> {
    fn bounded<T: std::str::FromStr>(text: &str) -> Option<T> {
        if text.len() > 64 {
            return None;
        }
        text.trim().parse().ok()
    }
    let (x, y, scale) = (bounded(x), bounded(y), bounded(scale));
    let select =
        |origin, scale| crate::session_coordinates::select(Some(Space { origin, scale }), None);
    if let (Some(x), Some(y), Some(scale)) = (x, y, scale) {
        if let Ok(space) = select((x, y), scale) {
            return Ok(space);
        }
    }
    // Diagnose overflow with the same geometry checks, never return a probe as a fallback.
    let mut bad = [x.is_none(), y.is_none(), true];
    if let Some(scale) = scale.filter(|&s| select((0, 0), s).is_ok()) {
        bad[2] = false;
        bad[0] |= x.is_some_and(|x| select((x, 0), scale).is_err());
        bad[1] |= y.is_some_and(|y| select((0, y), scale).is_err());
    }
    Err(bad)
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let input = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input;
    let mut invalid = if input.is_null() {
        [false; 3]
    } else {
        (*input).invalid
    };
    if let Some(r) = Legacy.chrome(hwnd, message, wp, lp, &invalid) {
        return r;
    }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lp.0);
        if let Err(error) = modeless::install_live(hwnd, &FIELDS, &[], &[IDOK.0, IDCANCEL.0]) {
            eprintln!("Session coordinate dialog control initialization failed: {error}");
            let _ = EndDialog(hwnd, 0);
            return 0;
        }
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
        for id in FIELDS {
            if let Ok(edit) = GetDlgItem(Some(hwnd), id) {
                SendMessageW(edit, 0x00C5, Some(WPARAM(64)), Some(LPARAM(0)));
            }
        }
        return 1;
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
    if message != WM_COMMAND || input.is_null() {
        return 0;
    }
    let command = (wp.0 & 0xffff) as i32;
    if wp.0 >> 16 == EN_CHANGE as usize {
        if let Some(i) = FIELDS.iter().position(|&id| id == command) {
            if invalid[i] {
                invalid[i] = false;
                (*input).invalid = invalid;
                Legacy.feedback(hwnd, &invalid, false);
            }
        }
    }
    if command != IDOK.0 {
        return 0;
    }
    let [x, y, scale] = FIELDS.map(|id| {
        let mut buffer = [0u16; 66];
        let count = GetDlgItemTextW(hwnd, id, &mut buffer) as usize;
        String::from_utf16_lossy(&buffer[..count])
    });
    match parse(&x, &y, &scale) {
        Ok(space) => {
            (*input).result = Some(space);
            let _ = EndDialog(hwnd, 1);
        }
        Err(bad) => {
            (*input).invalid = bad;
            Legacy.feedback(hwnd, &bad, true);
        }
    }
    1
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_coordinate_dialog_tests.rs"]
mod tests;
