//! Real legacy coordinate HWNDs and the exact fields rejected by the placement contract.
use super::*;
use crate::desktop::{
    modal_bitmap_fixture,
    shape_dialog::form::fixture::{assert_ring, press, read},
    workspace_window_fixture, Window,
};
use windows::{
    core::w,
    Win32::UI::{
        Controls::{EM_GETSEL, EM_SETSEL},
        Input::KeyboardAndMouse::{GetFocus, SetFocus},
    },
};

#[test]
fn explicit_fields_are_required_and_bounded() {
    let value = parse(" -1920 ", "-200", "1.5").unwrap();
    assert_eq!(value.origin, (-1920, -200));
    assert_eq!(value.scale, 1.5);
    let x = [true, false, false];
    let y = [false, true, false];
    let scale = [false, false, true];
    for (a, b, s, bad) in [
        ("", "0", "1", x),
        ("0", "", "1", y),
        ("0", "0", "", scale),
        ("0.5", "0", "1", x),
        ("2147483648", "0", "1", x),
        ("2147483647", "0", "1", x),
        ("0", "2147483646", "1.5", y),
        ("0", "0", "NaN", scale),
        ("0", "0", "0", scale),
        ("0", "0", "-1", scale),
        ("0", "0", "1e309", scale),
        ("0", "0", "0.01", scale),
        ("0", "0", "5000", scale),
        ("", "y", "-1", [true; 3]),
    ] {
        assert_eq!(parse(a, b, s).err(), Some(bad), "({a}, {b}) x {s}");
    }
    assert_eq!(parse(&"0".repeat(65), "0", "1").err(), Some(x));
    assert!(!Legacy.template().is_empty());
}

#[test]
fn legacy_graphite_preserves_explicit_fields_and_corrects_in_place() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = modal_bitmap_fixture::access_language();
        for cancel in [false, true] {
            let mut input = Input::default();
            let data = Legacy.template();
            let h = CreateDialogIndirectParamW(
                None,
                data.as_ptr().cast(),
                None,
                Some(procedure),
                LPARAM(&mut input as *mut _ as isize),
            )
            .unwrap();
            let guard = Window(h);
            let [x, y, scale] = FIELDS.map(|id| GetDlgItem(Some(h), id).unwrap());
            assert!([x, y, scale]
                .iter()
                .all(|&edit| GetWindowTextLengthW(edit) == 0));
            let [a, b, c] = [x, y, scale].map(|edit| {
                let mut r = RECT::default();
                GetWindowRect(edit, &mut r).unwrap();
                r
            });
            assert!(a.right < b.left && b.right < c.left && a.top == b.top && b.top == c.top);
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetFocus(Some(x));
            if !cancel {
                modal_bitmap_fixture::dialog_pair(h, "legacy-empty");
            }
            assert_eq!(GetFocus(), x);
            assert_eq!(
                read(h, 104),
                crate::ui_text::text("session-coordinates-help")
            );
            press(h, x, 13);
            assert!(input.result.is_none());
            assert_eq!(input.invalid, [true; 3]);
            SetDlgItemTextW(h, 102, w!("-200")).unwrap();
            SetDlgItemTextW(h, 103, w!("1.5")).unwrap();
            assert_eq!(input.invalid, [true, false, false]);
            SetDlgItemTextW(h, 101, w!("12.5")).unwrap();
            let _ = SetFocus(Some(scale));
            press(h, scale, 13);
            assert_eq!(GetFocus(), x);
            SendMessageW(x, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(3)));
            if !cancel {
                modal_bitmap_fixture::dialog_pair(h, "legacy-invalid");
            }
            assert!(input.result.is_none());
            assert_eq!(GetFocus(), x);
            assert_eq!(SendMessageW(x, EM_GETSEL, None, None).0, 1 | (3 << 16));
            assert_eq!(FIELDS.map(|id| read(h, id)), ["12.5", "-200", "1.5"]);
            assert_eq!(
                read(h, 104),
                crate::ui_text::text("session-coordinates-invalid")
            );
            assert_ring(h, x, true);
            assert_ring(h, y, false);
            if cancel {
                press(h, x, 27);
                assert!(input.result.is_none());
            } else {
                SetDlgItemTextW(h, 101, w!("-1920")).unwrap();
                assert_eq!(
                    read(h, 104),
                    crate::ui_text::text("session-coordinates-help")
                );
                assert_ring(h, x, false);
                press(h, x, 13);
                let result = input.result.unwrap();
                assert_eq!(result.origin, (-1920, -200));
                assert_eq!(result.scale, 1.5);
            }
            drop(guard);
            assert!(!modeless::tracks(h) && !IsWindow(Some(h)).as_bool());
        }
    });
}
