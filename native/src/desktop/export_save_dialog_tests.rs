//! Private-desktop regression for the one-stop Neuro-themed export dialog.
use super::*;
use crate::desktop::image::Image;
use windows::core::w;

#[test]
fn export_save_dialog_initializes_switches_formats_and_confirms() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let temp_dir =
            std::env::temp_dir().join(format!("otter-export-dialog-test-{}", std::process::id()));
        std::fs::create_dir(&temp_dir).unwrap();
        let profile = temp_dir.join("profile");
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("export host"),
            WS_POPUP,
            0,
            0,
            16,
            16,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let owner_raw = owner.0 as isize;
        for pass in 0..3 {
            let worker = std::thread::spawn(move || {
                unsafe extern "system" fn find(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
                    let slot = &mut *(lp.0 as *mut (isize, HWND));
                    if hwnd.0 as isize != slot.0 && IsWindowVisible(hwnd).as_bool() {
                        let mut class = [0u16; 16];
                        let len = GetClassNameW(hwnd, &mut class) as usize;
                        if len == 6 && String::from_utf16_lossy(&class[..len]) == "#32770" {
                            slot.1 = hwnd;
                            return false.into();
                        }
                    }
                    true.into()
                }
                let mut dialog = HWND::default();
                for _ in 0..300 {
                    let mut state = (owner_raw, HWND::default());
                    let _ =
                        EnumThreadWindows(tid, Some(find), LPARAM(&mut state as *mut _ as isize));
                    if !state.1.is_invalid() {
                        dialog = state.1;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert!(!dialog.is_invalid(), "export dialog did not open");
                struct CloseOnDrop(HWND);
                impl Drop for CloseOnDrop {
                    fn drop(&mut self) {
                        unsafe {
                            let _ = PostMessageW(
                                Some(self.0),
                                WM_COMMAND,
                                WPARAM(IDCANCEL.0 as usize),
                                LPARAM(0),
                            );
                        }
                    }
                }
                let guard = CloseOnDrop(dialog);
                let pick = |id, n| {
                    SendDlgItemMessageW(dialog, id, CB_SETCURSEL, WPARAM(n), LPARAM(0));
                    SendMessageW(
                        dialog,
                        WM_COMMAND,
                        Some(WPARAM(id as usize | ((CBN_SELCHANGE as usize) << 16))),
                        None,
                    );
                };
                if pass != 0 {
                    assert_eq!(read_field(dialog, beautify::ASPECT), "Auto");
                    assert_eq!(
                        read_field(dialog, beautify::HEADER),
                        crate::ui_text::text("beautify-header-none")
                    );
                    pick(beautify::ASPECT, 1);
                    assert_eq!(read_field(dialog, beautify::ASPECT), "16:9");
                    if pass == 1 {
                        return;
                    } // CloseOnDrop sends IDCANCEL.
                    let _ =
                        PostMessageW(Some(dialog), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
                    std::mem::forget(guard);
                    return;
                }
                pick(beautify::BACKGROUND, 1);
                let rect_of = |id| {
                    let mut rc = RECT::default();
                    GetWindowRect(GetDlgItem(Some(dialog), id).unwrap(), &mut rc).unwrap();
                    rc
                };
                let (l200, quality_rc, l201) =
                    (rect_of(200), rect_of(layout::QUALITY_ID), rect_of(201));
                assert!(
                    quality_rc.top >= l200.bottom && quality_rc.bottom <= l201.top,
                    "quality slider overlaps labels: {l200:?} / {quality_rc:?} / {l201:?}"
                );
                let (l306, shadow_rc) = (rect_of(306), rect_of(313));
                assert!(
                    shadow_rc.top >= l306.bottom,
                    "shadow slider overlaps label 306: {l306:?} / {shadow_rc:?}"
                );
                for id in [332, 333] {
                    let ctl = GetDlgItem(Some(dialog), id).unwrap();
                    assert_eq!(
                        GetWindowLongPtrW(ctl, GWL_STYLE) as u32 & 0xf,
                        BS_OWNERDRAW as u32
                    );
                    SendMessageW(ctl, BM_CLICK, None, None);
                }
                pick(beautify::ASPECT, 1);
                label(dialog, beautify::PADDING, "999").unwrap();
                assert!(
                    !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                        GetDlgItem(Some(dialog), IDOK.0).unwrap()
                    )
                    .as_bool()
                );
                label(dialog, beautify::PADDING, "32").unwrap();
                label(dialog, beautify::RADIUS, "9").unwrap();
                let shadow_before = read_field(dialog, beautify::SHADOW);
                SendDlgItemMessageW(dialog, 313, WM_KEYDOWN, WPARAM(0x27), LPARAM(0));
                let shadow_after_right = read_field(dialog, beautify::SHADOW);
                assert_ne!(shadow_after_right, shadow_before);
                SendDlgItemMessageW(dialog, 313, WM_KEYDOWN, WPARAM(0x26), LPARAM(0));
                let shadow_after_up = read_field(dialog, beautify::SHADOW);
                assert_ne!(shadow_after_up, shadow_after_right);
                SendDlgItemMessageW(dialog, 313, WM_KEYDOWN, WPARAM(0x28), LPARAM(0));
                assert_eq!(read_field(dialog, beautify::SHADOW), shadow_after_right);
                assert_eq!(read_field(dialog, beautify::ASPECT), "16:9");
                pick(beautify::HEADER, 1);
                assert_eq!(
                    read_field(dialog, beautify::HEADER),
                    crate::ui_text::text("beautify-header-mac")
                );
                pick(beautify::BACKGROUND, 9);
                assert!(
                    IsWindowVisible(GetDlgItem(Some(dialog), beautify::FIRST_COLOR).unwrap())
                        .as_bool()
                );
                // Wait for initial PNG size to settle so label 201 shows exact encoded size.
                let pending_text = crate::ui_text::text("export-size-pending");
                for _ in 0..300 {
                    let status = read_field(dialog, 201);
                    if !status.is_empty() && status != pending_text {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                for cmd in [103usize, 104, 102] {
                    let _ = SendMessageW(dialog, WM_COMMAND, Some(WPARAM(cmd)), None);
                    let ok_enabled = GetDlgItem(Some(dialog), IDOK.0).is_ok_and(|btn| {
                        windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(btn).as_bool()
                    });
                    assert!(
                        ok_enabled,
                        "IDOK must stay enabled without flicker across format switch"
                    );
                    let status = read_field(dialog, 201);
                    assert_ne!(
                        status, pending_text,
                        "size label must not flash back to pending during format switch"
                    );
                }
                let file_name = read_field(dialog, layout::FILE_EDIT_ID);
                assert!(
                    file_name.ends_with(".jpg"),
                    "expected .jpg filename, got {file_name}"
                );
                let ok_enabled = GetDlgItem(Some(dialog), IDOK.0).is_ok_and(|btn| {
                    windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(btn).as_bool()
                });
                assert!(ok_enabled, "export IDOK remained disabled");
                std::mem::forget(guard);
                let _ = PostMessageW(Some(dialog), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
            });
            let source = Source {
                image: Image {
                    width: 8,
                    height: 8,
                    pixels: vec![255; 8 * 8 * 4].into(),
                },
                editor: crate::editor::Editor::default(),
                style: Default::default(),
                opacity: 1.0,
            };
            let preference = preference::Preference::load(Some(&profile)).unwrap();
            let picked = choose(
                owner,
                source,
                "Otter_unit".into(),
                temp_dir.clone(),
                &preference,
                &|| None,
            )
            .unwrap();
            worker.join().unwrap();
            if pass == 1 {
                assert!(picked.is_none());
                continue;
            }
            let choice = picked.unwrap();
            if pass == 2 {
                let saved = preference.mark.clone();
                std::fs::write(&choice.path, b"synthetic conflict").unwrap();
                assert!(choice.commit().is_err());
                assert!(preference::Preference::load(Some(&profile)).unwrap().mark == saved);
                continue;
            }
            assert_eq!(choice.format, Format::Jpeg(85));
            assert_eq!(choice.path.file_name().unwrap(), "Otter_unit.jpg");
            let expected = choice.draft.encode(&false.into()).unwrap();
            let path = choice.path.clone();
            choice.commit().unwrap();
            assert_eq!(std::fs::read(path).unwrap().as_slice(), &*expected);
        }
        DestroyWindow(owner).unwrap();
        std::fs::remove_dir_all(temp_dir).unwrap();
    });
}
