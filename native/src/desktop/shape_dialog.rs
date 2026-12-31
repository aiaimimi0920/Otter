//! Single-field Graphite modals; lend state only during synchronous DialogBox calls without Canvas borrows.
#[path = "shape_dialog_form.rs"]
pub(super) mod form;
use self::form::Form::Group;
use crate::desktop::{
    modal_shell::{self, controls::Style},
    strip_theme::modeless,
};
use crate::win_prelude::windowsandmessaging::*;
use windows::core::HSTRING;
#[cfg(test)]
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

const INPUT: i32 = 101;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "shape_dialog_trigger_tests.rs"]
mod trigger_tests;
const ERROR: i32 = 102;
#[cfg(test)]
thread_local! {
    static FAIL_TRIGGER_AFFINITY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
const DWLP_USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    GroupName,
    Ratio,
    Step,
    Text,
    Parameters,
    Trigger,
    LocalTrigger,
    SerialRadius,
    Numeric(super::numeric_style::Kind),
}

struct InputState {
    value: String,
    mode: Mode,
    result: Option<String>,
    invalid: bool,
}

pub(super) unsafe fn show(owner: HWND, value: String, ratio: bool) -> Option<String> {
    show_input(owner, value, if ratio { Mode::Ratio } else { Mode::Step })
}
pub(super) unsafe fn show_parameters(owner: HWND, value: String) -> Option<String> {
    show_input(owner, value, Mode::Parameters)
}
pub(super) unsafe fn show_trigger(owner: HWND, value: String) -> Option<String> {
    show_input(owner, value, Mode::Trigger)
}
pub(super) unsafe fn show_local_trigger(owner: HWND, value: String) -> Option<String> {
    show_input(owner, value, Mode::LocalTrigger)
}
pub(super) unsafe fn show_group_name(owner: HWND, value: String) -> Option<String> {
    show_input(owner, value, Mode::GroupName)
}
pub(super) unsafe fn show_serial_radius(owner: HWND, value: String) -> Option<String> {
    show_input(owner, value, Mode::SerialRadius)
}
pub(super) unsafe fn show_numeric(
    owner: HWND,
    value: String,
    kind: super::numeric_style::Kind,
) -> Option<String> {
    show_input(owner, value, Mode::Numeric(kind))
}

unsafe fn show_input(owner: HWND, value: String, mode: Mode) -> Option<String> {
    let mut state = InputState {
        value,
        mode,
        result: None,
        invalid: false,
    };
    let template = template(mode);
    let result = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&mut state as *mut _ as isize),
    );
    if result == -1 {
        eprintln!(
            "native-shape-dialog: {}",
            windows::core::Error::from_win32()
        );
    }
    state.result
}

unsafe fn protect_trigger(hwnd: HWND) -> windows::core::Result<()> {
    #[cfg(test)]
    if FAIL_TRIGGER_AFFINITY.with(|fail| fail.replace(false)) {
        return Err(windows::core::Error::new(
            E_FAIL,
            "injected trigger affinity failure",
        ));
    }
    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
}

fn is_multiline(mode: Mode) -> bool {
    matches!(
        mode,
        Mode::Text | Mode::Parameters | Mode::Trigger | Mode::LocalTrigger
    )
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    let pointer = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_USER)) as *mut InputState;
    let group = !pointer.is_null() && (*pointer).mode == Mode::GroupName;
    let chrome = if group {
        Group.chrome(hwnd, message, wparam, lparam, &[(*pointer).invalid])
    } else {
        let extra = if !pointer.is_null() && is_multiline((*pointer).mode) {
            100
        } else {
            0
        };
        modal_shell::handle_chrome(
            hwnd,
            message,
            wparam,
            lparam,
            &[[10, 28, 320, 74 + extra]],
            Some(108 + extra),
        )
    };
    if let Some(r) = chrome {
        if message == WM_CTLCOLORSTATIC && !group && !pointer.is_null() && (*pointer).invalid {
            modal_shell::controls::danger_label(hwnd, wparam, lparam, ERROR);
        }
        return r;
    }
    if message == WM_INITDIALOG {
        let state = &*(lparam.0 as *const InputState);
        if matches!(state.mode, Mode::Trigger | Mode::LocalTrigger) {
            if let Err(error) = protect_trigger(hwnd) {
                // EndDialog during initialization retires the modal before it can show or take focus.
                eprintln!("native-trigger-dialog: capture protection unavailable: {error}");
                let _ = EndDialog(hwnd, 0);
                return 0;
            }
        }
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_USER), lparam.0);
        if let Err(error) = modeless::install_live(hwnd, &[INPUT], &[], &[IDOK.0, IDCANCEL.0]) {
            eprintln!("native-shape-dialog: control initialization failed: {error}");
            let _ = EndDialog(hwnd, 0);
            return 0;
        }
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
        let _ = SetDlgItemTextW(hwnd, INPUT, &HSTRING::from(&state.value));
        if let Ok(edit) = GetDlgItem(Some(hwnd), INPUT) {
            SendMessageW(
                edit,
                0x00C5,
                Some(WPARAM(
                    if matches!(state.mode, Mode::Trigger | Mode::LocalTrigger) {
                        crate::live_relay_trigger_command::MAX_TEXT
                    } else if state.mode == Mode::Parameters {
                        super::capability_parameters::MAX_TEXT
                    } else if state.mode == Mode::GroupName {
                        256
                    } else if state.mode == Mode::Text {
                        crate::text_annotation::MAX_TEXT_UNITS
                    } else {
                        32
                    },
                )),
                Some(LPARAM(0)),
            );
            SendMessageW(edit, 0x00B1, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        return 1;
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_USER), 0);
        return 0;
    }
    if message == WM_DRAWITEM && lparam.0 != 0 {
        let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
        let style = if item.CtlID == IDOK.0 as u32 {
            Style::Primary
        } else {
            Style::Ghost
        };
        modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
        return 1;
    }
    if message == WM_CLOSE {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if message != WM_COMMAND {
        return 0;
    }
    let command = wparam.0 & 0xffff;
    if command == IDCANCEL.0 as usize {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if pointer.is_null() {
        return 0;
    }
    let mode = (*pointer).mode;
    if command == INPUT as usize && wparam.0 >> 16 == EN_CHANGE as usize && (*pointer).invalid {
        (*pointer).invalid = false;
        if group {
            Group.feedback(hwnd, &[false], false);
        } else {
            let _ = SetDlgItemTextW(hwnd, ERROR, &HSTRING::from(help_for(mode)));
        }
        return 1;
    }
    if command != IDOK.0 as usize {
        return 0;
    }
    let mut buffer = vec![
        0u16;
        if matches!(mode, Mode::Trigger | Mode::LocalTrigger) {
            crate::live_relay_trigger_command::MAX_TEXT + 1
        } else if mode == Mode::Parameters {
            super::capability_parameters::MAX_TEXT + 1
        } else if group {
            // WM_SETTEXT can bypass EM_SETLIMITTEXT. Read one extra unit to reject truncation.
            258
        } else if mode == Mode::Text {
            crate::text_annotation::MAX_TEXT_UNITS + 1
        } else {
            33
        }
    ];
    let count = GetDlgItemTextW(hwnd, INPUT, &mut buffer) as usize;
    let text = String::from_utf16_lossy(&buffer[..count]);
    let valid = if mode == Mode::Trigger {
        crate::live_relay_trigger_command::Command::parse(&text).is_ok()
    } else if mode == Mode::LocalTrigger {
        serde_json::from_str::<crate::live_relay_trigger_registration::Condition>(&text).is_ok_and(
            |condition| {
                condition.validate().is_ok()
                    && condition.revision <= crate::live_input::MAX_SEQUENCE
            },
        )
    } else if mode == Mode::Parameters {
        super::capability_parameters::parse(&text).is_some()
    } else if group {
        !text.is_empty() && text.len() <= 256 && !text.chars().any(char::is_control)
    } else if let Mode::Numeric(kind) = mode {
        kind.parse(&text).is_some()
    } else if mode == Mode::Text {
        crate::text_annotation::TextAnnotation::restored(&text, "微软雅黑", 16.0, false).is_some()
    } else if mode == Mode::Ratio {
        crate::shape_value::ratio(&text).is_some()
    } else if mode == Mode::SerialRadius {
        crate::shape_value::step(&text).is_some_and(|value| (8..=999).contains(&value))
    } else {
        crate::shape_value::step(&text).is_some()
    };
    if valid {
        (*pointer).result = Some(text);
        let _ = EndDialog(hwnd, 1);
    } else {
        (*pointer).invalid = true;
        if group {
            Group.feedback(hwnd, &[true], true);
            return 1;
        }
        let message = if matches!(mode, Mode::Trigger | Mode::LocalTrigger) {
            crate::ui_text::text("shape-trigger-invalid")
        } else if mode == Mode::Parameters {
            crate::ui_text::text("shape-json-invalid")
        } else if let Mode::Numeric(kind) = mode {
            kind.hint()
        } else if mode == Mode::Text {
            crate::ui_text::text("shape-text-invalid")
        } else if mode == Mode::Ratio {
            crate::ui_text::text("shape-ratio-invalid")
        } else if mode == Mode::SerialRadius {
            crate::ui_text::text("shape-radius-invalid")
        } else {
            crate::ui_text::text("shape-step-invalid")
        };
        let _ = SetDlgItemTextW(hwnd, ERROR, &HSTRING::from(message));
    }
    1
}

fn title_for(mode: Mode) -> &'static str {
    if mode == Mode::LocalTrigger {
        crate::ui_text::text("shape-local-trigger-title")
    } else if mode == Mode::Trigger {
        crate::ui_text::text("shape-trigger-title")
    } else if mode == Mode::Parameters {
        crate::ui_text::text("shape-parameters-title")
    } else if let Mode::Numeric(kind) = mode {
        kind.title()
    } else if is_multiline(mode) {
        crate::ui_text::text("shape-text-title")
    } else if mode == Mode::Ratio {
        crate::ui_text::text("shape-ratio-title")
    } else if mode == Mode::SerialRadius {
        crate::ui_text::text("shape-radius-title")
    } else {
        crate::ui_text::text("shape-step-title")
    }
}

fn help_for(mode: Mode) -> &'static str {
    if mode == Mode::LocalTrigger {
        crate::ui_text::text("shape-local-trigger-help")
    } else if mode == Mode::Trigger {
        crate::ui_text::text("shape-trigger-help")
    } else if mode == Mode::Parameters {
        crate::ui_text::text("shape-parameters-help")
    } else if let Mode::Numeric(kind) = mode {
        kind.hint()
    } else if is_multiline(mode) {
        crate::ui_text::text("shape-text-help")
    } else if mode == Mode::Ratio {
        crate::ui_text::text("shape-ratio-help")
    } else if mode == Mode::SerialRadius {
        crate::ui_text::text("shape-radius-help")
    } else {
        crate::ui_text::text("shape-step-help")
    }
}

fn template(mode: Mode) -> Vec<u32> {
    if mode == Mode::GroupName {
        return Group.template();
    }
    let text_input = is_multiline(mode);
    let extra = if text_input { 100u16 } else { 0u16 };
    let title = title_for(mode);
    let help = help_for(mode);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let fy = 108 + extra;
    let items = [
        (modal_shell::TITLE_ID, 0x82, 0x000D, 0, 0, 340, 24, title),
        (modal_shell::CLOSE_ID, 0x80, btn, 314, 4, 20, 16, ""),
        (
            INPUT as u16,
            0x81,
            WS_BORDER.0
                | WS_TABSTOP.0
                | if text_input {
                    WS_VSCROLL.0
                        | ES_MULTILINE as u32
                        | ES_WANTRETURN as u32
                        | ES_AUTOVSCROLL as u32
                } else {
                    ES_AUTOHSCROLL as u32
                },
            18,
            36,
            304,
            17 + extra,
            "",
        ),
        (ERROR as u16, 0x82, 0, 18, 58 + extra, 304, 38, help),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            262,
            fy + 5,
            68,
            18,
            crate::ui_text::text("common-cancel"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            btn,
            128,
            fy + 5,
            128,
            18,
            if mode == Mode::LocalTrigger {
                crate::ui_text::text("shape-allow-callback")
            } else {
                crate::ui_text::text("common-ok")
            },
        ),
    ];
    form::encode(title, 340, fy + 28, &items)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "shape_dialog_tests.rs"]
mod tests;
