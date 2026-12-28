//! Private-desktop regression for the streamlined dark-glass Export & Collapsible Beautify modal.

#[path = "export_footer_tests.rs"]
mod footer;
use super::*;
use crate::desktop::image::Image;
use windows::core::w;

unsafe fn check_preview_sampling(owner: HWND) {
    use windows::Win32::Graphics::Gdi::*;
    let image = Image {
        width: 128,
        height: 64,
        pixels: [0, 0, 0, 255, 255, 255, 255, 255].repeat(64 * 64).into(),
    };
    let margin = (windows::Win32::UI::HiDpi::GetDpiForWindow(owner).max(96) / 12) as i32;
    let side = 64 + 2 * margin;
    let output = crate::desktop::capture::synthetic(side, side, |dc| {
        let mode = GetStretchBltMode(dc);
        let item = DRAWITEMSTRUCT {
            hwndItem: owner,
            hDC: dc,
            rcItem: RECT {
                right: side,
                bottom: side,
                ..Default::default()
            },
            ..Default::default()
        };
        dialog_controls::skin::preview(&item, Some(&image));
        assert_eq!(GetStretchBltMode(dc), mode);
        Ok(())
    })
    .unwrap();
    let sample = |x: i32, y: i32| output.pixels[(((y + margin) * side + x + margin) * 4) as usize];
    // Two opposite pixels must blend instead of collapsing into black bars.
    assert!((105..=150).contains(&sample(32, 32)), "{}", sample(32, 32));
    for x in 2..62 {
        assert_eq!(sample(x, 4), sample(2, 4));
    }
}

#[test]
fn export_save_dialog_initializes_switches_formats_and_confirms() {
    let mut controls = beautify::Controls::default();
    for enabled in [false, true] {
        controls.enabled = enabled;
        assert!(matches!(controls.style_for(beautify::TOGGLE),
            Some(crate::desktop::modal_shell::controls::Style::Switch { on }) if on == enabled));
    }
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let temp_dir =
            std::env::temp_dir().join(format!("otter-export-dialog-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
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
        check_preview_sampling(owner);
        let owner_raw = owner.0 as isize;
        for pass in 0..4 {
            let expected = if pass == 1 {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            SetWindowDisplayAffinity(owner, expected).unwrap();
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
                let mut affinity = 0;
                GetWindowDisplayAffinity(dialog, &mut affinity).unwrap();
                assert_eq!(affinity, expected.0);
                let visible = |id| IsWindowVisible(GetDlgItem(Some(dialog), id).unwrap()).as_bool();
                if pass == 3 {
                    assert!(visible(zoom::ORIGINAL));
                    assert!(visible(zoom::CURRENT));
                    assert!(!visible(zoom::GRID));
                    SendDlgItemMessageW(dialog, zoom::CURRENT, BM_CLICK, WPARAM(0), LPARAM(0));
                    assert!(visible(zoom::GRID));
                    assert_eq!(read_field(dialog, layout::PREVIEW_EXTENT), "64 × 64");
                    SendDlgItemMessageW(dialog, zoom::ORIGINAL, BM_CLICK, WPARAM(0), LPARAM(0));
                    assert!(!visible(zoom::GRID));
                    assert_eq!(read_field(dialog, layout::PREVIEW_EXTENT), "8 × 8");
                    SendDlgItemMessageW(dialog, zoom::CURRENT, BM_CLICK, WPARAM(0), LPARAM(0));
                    let _ =
                        PostMessageW(Some(dialog), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
                    std::mem::forget(guard);
                    return;
                }
                assert!(GetDlgItem(Some(dialog), zoom::ORIGINAL).is_err());

                // Default PNG + Beautify OFF: quality slider & inner frame controls stay hidden.
                assert!(!visible(layout::QUALITY_ID), "PNG hides quality slider");
                assert!(
                    !visible(beautify::BG_BASE),
                    "Beautify OFF hides inner swatches"
                );
                assert!(
                    !visible(beautify::PADDING),
                    "Beautify OFF hides padding slider"
                );

                if pass != 0 {
                    SendDlgItemMessageW(dialog, beautify::TOGGLE, BM_CLICK, WPARAM(0), LPARAM(0));
                    assert!(visible(beautify::RATIO_BASE + 1));
                    SendDlgItemMessageW(
                        dialog,
                        beautify::RATIO_BASE + 1,
                        BM_CLICK,
                        WPARAM(0),
                        LPARAM(0),
                    );
                    if pass == 1 {
                        return; // CloseOnDrop sends IDCANCEL.
                    }
                    let _ =
                        PostMessageW(Some(dialog), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
                    std::mem::forget(guard);
                    return;
                }

                // Expand Beautify and verify presets, custom colors, ratio/header pills, and sliders.
                SendDlgItemMessageW(dialog, beautify::TOGGLE, BM_CLICK, WPARAM(0), LPARAM(0));
                assert!(visible(beautify::BG_BASE));
                assert!(!visible(beautify::FIRST_COLOR));
                SendDlgItemMessageW(
                    dialog,
                    beautify::BG_BASE + 9,
                    BM_CLICK,
                    WPARAM(0),
                    LPARAM(0),
                );
                assert!(visible(beautify::FIRST_COLOR));

                for id in [layout::PREVIEW_BEFORE, layout::PREVIEW_AFTER] {
                    let ctl = GetDlgItem(Some(dialog), id).unwrap();
                    SendMessageW(ctl, BM_CLICK, None, None);
                    SendMessageW(
                        ctl,
                        0x00F4,
                        Some(WPARAM(BS_DEFPUSHBUTTON as usize)),
                        Some(LPARAM(1)),
                    );
                    assert_eq!(
                        GetWindowLongPtrW(ctl, GWL_STYLE) as u32 & 0xf,
                        BS_OWNERDRAW as u32,
                        "BM_SETSTYLE must never strip BS_OWNERDRAW and trigger UxTheme scale jitter"
                    );
                }

                // Switching background swatches must clear #D9FF38 accent on the previous swatch even if focused.
                SendDlgItemMessageW(dialog, beautify::BG_BASE, BM_CLICK, WPARAM(0), LPARAM(0));
                SendDlgItemMessageW(
                    dialog,
                    beautify::BG_BASE + 1,
                    BM_CLICK,
                    WPARAM(0),
                    LPARAM(0),
                );
                {
                    use windows::Win32::{Graphics::Gdi::*, UI::Controls::*};
                    let has_accent = |id: i32, state: ODS_FLAGS| {
                        let btn = GetDlgItem(Some(dialog), id).unwrap();
                        let mut rc = RECT::default();
                        GetClientRect(btn, &mut rc).unwrap();
                        let dc = CreateCompatibleDC(None);
                        let bmp = CreateBitmap(rc.right, rc.bottom, 1, 32, None);
                        let old = SelectObject(dc, bmp.into());
                        let dis = DRAWITEMSTRUCT {
                            CtlType: ODT_BUTTON,
                            CtlID: id as u32,
                            hwndItem: btn,
                            itemState: state,
                            hDC: dc,
                            rcItem: rc,
                            ..Default::default()
                        };
                        SendMessageW(
                            dialog,
                            WM_DRAWITEM,
                            Some(WPARAM(id as usize)),
                            Some(LPARAM(&dis as *const _ as isize)),
                        );
                        let target = modal_shell::bgr(modal_shell::accent());
                        let mut found = false;
                        for y in 0..rc.bottom {
                            for x in 0..rc.right {
                                if GetPixel(dc, x, y) == target {
                                    found = true;
                                }
                            }
                        }
                        SelectObject(dc, old);
                        let _ = DeleteObject(bmp.into());
                        let _ = DeleteDC(dc);
                        found
                    };
                    assert!(
                        !has_accent(beautify::BG_BASE, ODS_FOCUS),
                        "deselected swatch must not keep yellow highlight even with ODS_FOCUS"
                    );
                    assert!(
                        has_accent(beautify::BG_BASE + 1, ODS_FLAGS(0)),
                        "newly selected swatch must show yellow highlight"
                    );
                }

                SendDlgItemMessageW(
                    dialog,
                    beautify::RATIO_BASE + 1,
                    BM_CLICK,
                    WPARAM(0),
                    LPARAM(0),
                );
                SendDlgItemMessageW(
                    dialog,
                    beautify::HEADER_BASE + 1,
                    BM_CLICK,
                    WPARAM(0),
                    LPARAM(0),
                );
                let shadow_before = read_field(dialog, beautify::SHADOW_LABEL);
                SendDlgItemMessageW(
                    dialog,
                    beautify::SHADOW_SLIDER,
                    WM_KEYDOWN,
                    WPARAM(0x27),
                    LPARAM(0),
                );
                let shadow_after_right = read_field(dialog, beautify::SHADOW_LABEL);
                assert_ne!(shadow_after_right, shadow_before);
                SendDlgItemMessageW(
                    dialog,
                    beautify::SHADOW_SLIDER,
                    WM_KEYDOWN,
                    WPARAM(0x28),
                    LPARAM(0),
                );
                assert_eq!(read_field(dialog, beautify::SHADOW_LABEL), shadow_before);

                let ready = crate::ui_text::text("export-preview-ready");
                for _ in 0..300 {
                    if read_field(dialog, layout::STATUS_LABEL_ID) == ready {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert_eq!(read_field(dialog, layout::STATUS_LABEL_ID), ready);

                for cmd in [103usize, 104, 102] {
                    let _ = SendMessageW(dialog, WM_COMMAND, Some(WPARAM(cmd)), None);
                    let expect_quality = matches!(cmd, 102 | 104);
                    assert_eq!(visible(layout::QUALITY_ID), expect_quality);
                    let ok_enabled = GetDlgItem(Some(dialog), IDOK.0).is_ok_and(|btn| {
                        windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(btn).as_bool()
                    });
                    assert!(
                        ok_enabled,
                        "IDOK must be enabled after switching to command {cmd}"
                    );
                    let status = read_field(dialog, layout::STATUS_LABEL_ID);
                    assert_eq!(
                        status, ready,
                        "preview label immediately after switching to command {cmd}"
                    );
                }

                let file_name = read_field(dialog, layout::FILE_EDIT_ID);
                assert!(
                    file_name.ends_with(".jpg"),
                    "expected .jpg filename, got {file_name}"
                );
                crate::desktop::modal_bitmap_fixture::print(dialog, "export-expanded");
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
            let picked = choose_zoom(
                owner,
                source,
                "Otter_unit".into(),
                temp_dir.clone(),
                &preference,
                &|| None,
                (pass == 3).then_some(otter_core::export_zoom_policy::PinZoomSnapshot {
                    natural_size: (8, 8),
                    display_size: (64, 64),
                    pixel_view: otter_core::pin_pixel_view::PixelViewConfig {
                        crisp_upscale: true,
                        show_grid: true,
                    },
                }),
            )
            .unwrap();
            worker.join().unwrap();
            if pass == 1 {
                assert!(picked.is_none());
                continue;
            }
            let choice = picked.unwrap();
            if pass == 3 {
                let png = choice.draft.encode(&false.into()).unwrap();
                let image = crate::desktop::export::decode_png(png.to_vec());
                assert_eq!((image.width, image.height), (64, 64));
                assert!(choice.draft.source.style.zoom.unwrap().bake_grid);
                continue;
            }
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
