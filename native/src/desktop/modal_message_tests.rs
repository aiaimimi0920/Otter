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
fn bundle_buttons_edit_only_the_local_choice_and_keep_cancel_default() {
    unsafe {
        let state = vision_state(HWND::default(), AiVisionPrefs::default(), false);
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
        for i in [0, 1, 2, 3] {
            let button = GetDlgItem(Some(hwnd), VISION_BASE + i).unwrap();
            SendMessageW(button, BM_CLICK, None, None);
            let prefs = state.spec.vision.as_ref().unwrap().get();
            assert_eq!(prefs.max_long_edge, EDGES[i.min(2) as usize]);
            assert_eq!(prefs.trim_solid_margins, i != 3);
        }
        assert_eq!(
            (SendMessageW(hwnd, DM_GETDEFID, None, None).0 & 0xffff) as i32,
            IDCANCEL.0
        );
    }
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

        assert!(state.scrollable.get());
        assert_eq!(
            (SendMessageW(hwnd, DM_GETDEFID, None, None).0 & 0xffff) as i32,
            IDCANCEL.0
        );
        let edit = GetDlgItem(Some(hwnd), BODY_EDIT_ID).unwrap();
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
        assert_eq!(sample, modal_shell::bgr(modal_shell::BG_HEADER));
        let _ = windows::Win32::Graphics::Gdi::SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = windows::Win32::Graphics::Gdi::DeleteDC(mem);
        let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(hwnd), screen);
    }
}
