//! Existing verification matrix for generic native input dialogs; an independent test leaf preserving the original module's test identities.
use super::form::fixture::{assert_ring, press, read};
use super::*;
use crate::desktop::{modal_bitmap_fixture, workspace_window_fixture, Window};
use windows::Win32::UI::{
    Controls::{EM_GETSEL, EM_SETSEL},
    Input::KeyboardAndMouse::{GetFocus, SetFocus},
};

#[test]
fn group_name_graphite_preserves_selection_and_corrects_in_place() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = modal_bitmap_fixture::access_language();
        for cancel in [false, true] {
            let mut state = InputState {
                value: "湖畔系列".into(),
                mode: Mode::GroupName,
                result: None,
                invalid: false,
            };
            let data = template(state.mode);
            let h = CreateDialogIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(procedure),
                LPARAM(&mut state as *mut _ as isize),
            )
            .unwrap();
            let guard = Window(h);
            let edit = GetDlgItem(Some(h), INPUT).unwrap();
            let mut confirm = RECT::default();
            let mut discard = RECT::default();
            GetWindowRect(GetDlgItem(Some(h), IDCANCEL.0).unwrap(), &mut discard).unwrap();
            GetWindowRect(GetDlgItem(Some(h), IDOK.0).unwrap(), &mut confirm).unwrap();
            assert!(discard.right < confirm.left && discard.top == confirm.top);
            assert_eq!(SendMessageW(edit, EM_GETSEL, None, None).0, 4 << 16);
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetFocus(Some(edit));
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(3)));
            if !cancel {
                modal_bitmap_fixture::dialog_pair(h, "group-name");
            }
            assert_eq!(GetFocus(), edit);
            assert_eq!(SendMessageW(edit, EM_GETSEL, None, None).0, 1 | (3 << 16));
            assert_eq!(read(h, INPUT), "湖畔系列");
            assert!(read(h, ERROR).is_empty());
            SetDlgItemTextW(h, INPUT, windows::core::w!("")).unwrap();
            press(h, edit, 13);
            assert!(state.result.is_none() && state.invalid);
            assert_eq!(read(h, ERROR), crate::ui_text::text("shape-name-invalid"));
            if !cancel {
                modal_bitmap_fixture::dialog_pair(h, "group-invalid");
            }
            assert_eq!(GetFocus(), edit);
            assert_ring(h, edit, true);
            SetDlgItemTextW(h, INPUT, windows::core::w!("summer • 02")).unwrap();
            assert!(read(h, ERROR).is_empty());
            assert_ring(h, edit, false);
            press(h, edit, if cancel { 27 } else { 13 });
            assert_eq!(state.result.as_deref(), (!cancel).then_some("summer • 02"));
            drop(guard);
            assert!(!modeless::tracks(h) && !IsWindow(Some(h)).as_bool());
        }
    });
}

#[test]
fn group_name_dialog_accepts_unicode_and_rejects_empty_or_byte_overflow() {
    for (value, accepted) in [
        ("测试分组".to_owned(), true),
        (String::new(), false),
        ("中".repeat(86), false),
        ("a".repeat(256), true),
        ("a".repeat(257), false),
        ("a\u{7f}b".to_owned(), false),
    ] {
        let mut state = InputState {
            value: value.clone(),
            mode: Mode::GroupName,
            result: None,
            invalid: false,
        };
        let data = template(state.mode);
        let result = unsafe {
            DialogBoxIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(test_procedure),
                LPARAM(&mut state as *mut _ as isize),
            )
        };
        assert_ne!(result, -1);
        assert_eq!(state.result, accepted.then_some(value));
    }
}
unsafe extern "system" fn test_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    let result = procedure(hwnd, message, wparam, lparam);
    if message == WM_INITDIALOG {
        // No user input: submit first, then queued cancellation closes on validation failure to prevent hung tests.
        let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
        let _ = PostMessageW(
            Some(hwnd),
            WM_COMMAND,
            WPARAM(IDCANCEL.0 as usize),
            LPARAM(0),
        );
    }
    result
}
#[test]
fn native_parameter_dialog_accepts_objects_without_coercing_json_types() {
    for (value, accepted) in [
        (r#"{"文字":"测试","number":2,"empty":null}"#, true),
        ("{}", true),
        ("[]", false),
        ("bad", false),
    ] {
        let mut state = InputState {
            value: value.into(),
            mode: Mode::Parameters,
            result: None,
            invalid: false,
        };
        let data = template(state.mode);
        let result = unsafe {
            DialogBoxIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(test_procedure),
                LPARAM(&mut state as *mut _ as isize),
            )
        };
        assert_ne!(result, -1);
        assert_eq!(state.result.as_deref(), accepted.then_some(value));
    }
}
#[test]
fn native_numeric_dialog_validates_decimal_values_before_returning() {
    use super::super::numeric_style::Kind;
    for (kind, value, accepted) in [
        (Kind::Width, "12.5", true),
        (Kind::Width, "NaN", false),
        (Kind::EraserWidth, "4.25", true),
        (Kind::EraserWidth, "3.9", false),
        (Kind::EffectWidth, "200", true),
        (Kind::EffectWidth, "3.99", false),
        (Kind::MosaicCell, "2.4", true),
        (Kind::MosaicCell, "64.1", false),
        (Kind::Opacity, "0", true),
        (Kind::Opacity, "100.1", false),
        (Kind::BlurStrength, "2.4", true),
        (Kind::BlurStrength, "64.1", false),
        (Kind::BlurDefaultStrength, "2.4", true),
        (Kind::BlurDefaultStrength, "1.99", false),
    ] {
        let mut state = InputState {
            value: value.into(),
            mode: Mode::Numeric(kind),
            result: None,
            invalid: false,
        };
        let data = template(state.mode);
        let result = unsafe {
            DialogBoxIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(test_procedure),
                LPARAM(&mut state as *mut _ as isize),
            )
        };
        assert_ne!(result, -1);
        assert_eq!(
            state.result.as_deref(),
            if accepted { Some(value) } else { None }
        );
    }
}
#[test]
fn native_serial_radius_dialog_accepts_only_supported_range() {
    for (value, accepted) in [("7", false), ("8", true), ("999", true), ("1000", false)] {
        let mut state = InputState {
            value: value.into(),
            mode: Mode::SerialRadius,
            result: None,
            invalid: false,
        };
        let data = template(state.mode);
        let result = unsafe {
            DialogBoxIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(test_procedure),
                LPARAM(&mut state as *mut _ as isize),
            )
        };
        assert_ne!(result, -1);
        assert_eq!(
            state.result.as_deref(),
            if accepted { Some(value) } else { None }
        );
    }
}
#[test]
fn native_dialog_template_accepts_valid_input_and_rejects_invalid_input() {
    for (text, ratio, text_input, accepted) in [
        ("2.5:1", true, false, true),
        ("0:1", true, false, false),
        ("7", false, false, true),
        ("-1", false, false, false),
        ("你好 Otter\r\n第二行 🦦", false, true, true),
        // Edit restoration permits empty/whitespace original text; text_input's new constructor still rejects it for new text.
        (" \r\n ", false, true, true),
        ("", false, true, true),
    ] {
        let mut state = InputState {
            value: text.into(),
            mode: if text_input {
                Mode::Text
            } else if ratio {
                Mode::Ratio
            } else {
                Mode::Step
            },
            result: None,
            invalid: false,
        };
        let data = template(state.mode);
        let result = unsafe {
            DialogBoxIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(test_procedure),
                LPARAM(&mut state as *mut _ as isize),
            )
        };
        assert_ne!(result, -1, "dialog template must be accepted by Windows");
        assert_eq!(
            state.result.as_deref(),
            if accepted { Some(text) } else { None }
        );
    }
}
