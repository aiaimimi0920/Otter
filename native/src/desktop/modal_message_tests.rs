//! Unit and real-HWND regressions for the dark right-angle `modal_message` shell.
use super::*;

struct WindowGuard(HWND);
impl Drop for WindowGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

#[test]
fn spec_maps_button_combinations_default_slots_and_escape_targets() {
    let ok = build_spec(
        None,
        "done".into(),
        "Otter".into(),
        MB_OK | MB_ICONINFORMATION,
    );
    assert_eq!(ok.buttons.len(), 1);
    assert_eq!(ok.default_id, IDOK.0);
    assert_eq!(ok.cancel_id, IDOK.0);
    assert_eq!(ok.tone, Tone::Info);

    for (default, expected) in [(MB_DEFBUTTON2, IDCANCEL.0), (MB_DEFBUTTON3, IDOK.0)] {
        let spec = build_spec(
            None,
            "continue?".into(),
            "Otter".into(),
            MB_OKCANCEL | default,
        );
        assert_eq!(
            spec.buttons
                .iter()
                .map(|button| button.id)
                .collect::<Vec<_>>(),
            [IDOK.0, IDCANCEL.0]
        );
        assert_eq!(spec.default_id, expected);
        assert_eq!(spec.cancel_id, IDCANCEL.0);
    }

    let yes_no = build_spec(
        None,
        "replace?".into(),
        "Otter".into(),
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    );
    assert_eq!(
        yes_no.buttons.iter().map(|b| b.id).collect::<Vec<_>>(),
        vec![IDYES.0, IDNO.0]
    );
    assert_eq!(yes_no.default_id, IDNO.0);
    assert_eq!(yes_no.cancel_id, IDNO.0);
    assert_eq!(yes_no.tone, Tone::Warning);

    let ync = build_spec(
        None,
        "confirm\nline2".into(),
        "".into(),
        MB_YESNOCANCEL | MB_ICONERROR | MB_DEFBUTTON3,
    );
    assert_eq!(
        ync.buttons.iter().map(|b| b.id).collect::<Vec<_>>(),
        vec![IDYES.0, IDNO.0, IDCANCEL.0]
    );
    assert_eq!(ync.default_id, IDCANCEL.0);
    assert_eq!(ync.cancel_id, IDCANCEL.0);
    assert_eq!(ync.tone, Tone::Error);
    assert_eq!(ync.caption, "Otter");
    assert_eq!(ync.body, "confirm\r\nline2");
}

#[test]
fn routine_feedback_returns_without_disabling_owner_and_reclaims_notices() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let state = message_state(build_spec(None, "Panel".into(), "Otter".into(), MB_OK));
        let template = layout::zero_child_template();
        let hwnd = CreateDialogIndirectParamW(
            None,
            template.as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&state as *const State as isize),
        )
        .unwrap();
        let guard = WindowGuard(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let focus = GetFocus();
        for i in 0..5 {
            assert_eq!(
                show(
                    Some(hwnd),
                    format!("Unavailable {i}"),
                    "Otter",
                    MB_OK | MB_ICONWARNING
                ),
                MESSAGEBOX_RESULT(0)
            );
            assert!(IsWindowEnabled(hwnd).as_bool());
            assert_eq!(GetFocus(), focus);
        }
        let feedback = FEEDBACK.take().unwrap();
        assert_eq!(feedback.entries.len(), 4);
        assert!(feedback.entries.iter().all(|n| n.window().is_some()));
        drop(guard);
        assert!(feedback.stack.window().is_none());
        assert!(feedback.entries.iter().all(|n| n.window().is_none()));
    });
}
#[test]
fn modeless_hwnd_preserves_long_scrollable_body_default_id_and_dark_surface() {
    unsafe {
        let long_body = "Untrusted payload line: {\"key\": 42}\n".repeat(260);
        let spec = build_spec(
            None,
            long_body.clone(),
            "Confirm remote action".into(),
            MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3,
        );
        let expected = normalize_newlines(&long_body);
        let state = State {
            spec,
            font: std::cell::Cell::new(HFONT::default()),
            card_rc: std::cell::Cell::new(RECT::default()),
            text_rc: std::cell::Cell::new(RECT::default()),
            footer_top: std::cell::Cell::new(0),
            scrollable: std::cell::Cell::new(false),
        };
        let template = layout::zero_child_template();
        let hwnd = CreateDialogIndirectParamW(
            None,
            template.as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&state as *const State as isize),
        )
        .unwrap();
        let _guard = WindowGuard(hwnd);

        let [cancel, no, yes] = [IDCANCEL, IDNO, IDYES].map(|id| {
            let mut rc = RECT::default();
            GetWindowRect(GetDlgItem(Some(hwnd), id.0).unwrap(), &mut rc).unwrap();
            rc
        });
        assert!(cancel.right < no.left && no.right < yes.left);
        assert!(state.scrollable.get());
        let before = GetDlgItem(Some(hwnd), BODY_EDIT_ID).unwrap();
        crate::desktop::modal_bitmap_fixture::dialog_pair(hwnd, "decision-long");
        assert_eq!(
            (SendMessageW(hwnd, DM_GETDEFID, None, None).0 & 0xffff) as i32,
            IDCANCEL.0
        );
        let edit = GetDlgItem(Some(hwnd), BODY_EDIT_ID).unwrap();
        assert_eq!(edit, before);
        let len = GetWindowTextLengthW(edit) as usize;
        let mut buf = vec![0u16; len + 1];
        let copied = GetWindowTextW(edit, &mut buf) as usize;
        assert_eq!(String::from_utf16_lossy(&buf[..copied]), expected);

        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc).unwrap();
        let screen = windows::Win32::Graphics::Gdi::GetDC(Some(hwnd));
        let mem = windows::Win32::Graphics::Gdi::CreateCompatibleDC(Some(screen));
        let bmp =
            windows::Win32::Graphics::Gdi::CreateCompatibleBitmap(screen, rc.right, rc.bottom);
        let old = windows::Win32::Graphics::Gdi::SelectObject(mem, HGDIOBJ(bmp.0));
        SendMessageW(hwnd, WM_ERASEBKGND, Some(WPARAM(mem.0 as usize)), None);
        let sample = windows::Win32::Graphics::Gdi::GetPixel(mem, 4, 4);
        assert!(crate::desktop::strip_theme::modeless::tracks(hwnd));
        {
            use neuro_mini_ui::theme::{Graphite, Preference};
            assert_eq!(sample, modal_shell::bgr(Graphite::Dark.colors().panel));
            crate::desktop::strip_theme::publish(Preference::Light);
            SendMessageW(hwnd, WM_ERASEBKGND, Some(WPARAM(mem.0 as usize)), None);
            let light = Graphite::Light.colors();
            assert_eq!(
                windows::Win32::Graphics::Gdi::GetPixel(mem, 4, 4),
                modal_shell::bgr(light.panel)
            );
            SendMessageW(
                hwnd,
                WM_CTLCOLORSTATIC,
                Some(WPARAM(mem.0 as usize)),
                Some(LPARAM(edit.0 as isize)),
            );
            assert_eq!(
                windows::Win32::Graphics::Gdi::GetTextColor(mem),
                modal_shell::bgr(light.text)
            );
            assert_eq!(GetWindowTextLengthW(edit) as usize, len);
            crate::desktop::strip_theme::publish(Preference::Dark);
            assert_eq!(GetDlgItem(Some(hwnd), BODY_EDIT_ID).unwrap(), edit);
            assert_eq!(
                (SendMessageW(hwnd, DM_GETDEFID, None, None).0 & 0xffff) as i32,
                IDCANCEL.0
            );
        }
        let _ = windows::Win32::Graphics::Gdi::SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = windows::Win32::Graphics::Gdi::DeleteDC(mem);
        let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(hwnd), screen);
    }
}
