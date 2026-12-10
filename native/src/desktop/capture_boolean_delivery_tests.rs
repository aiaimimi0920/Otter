//! Private-desktop regression for the Alt system-menu guard and copy delivery.
use super::*;
use crate::desktop::capture_boolean_mask_delivery::SelectedCapture;
use crate::desktop::workspace_window_fixture::with_private_input_desktop;

use super::boolean_tests::{at, key, keyboard_guard, state};

#[test]
fn localized_boolean_hud_formats_all_gap_modes_without_key_fallback() {
    use crate::ui_text::{format_for, text_for, DisplayLanguage};
    for (language, labels, gap_names) in [
        (
            DisplayLanguage::English,
            ["Tab", "Cut out", "Add region"],
            ["Transparent", "White", "Dark"],
        ),
        (
            DisplayLanguage::SimplifiedChinese,
            ["Tab 精调", "临时挖空", "增选范围"],
            ["透明镂空", "纯白衬底", "深灰衬底"],
        ),
    ] {
        for (key, fragment) in ["capture-tab-hint", "capture-alt-cutout", "capture-alt-add"]
            .into_iter()
            .zip(labels)
        {
            assert!(text_for(language, key).contains(fragment));
        }
        for (key, expected) in [
            "capture-gap-transparent",
            "capture-gap-white",
            "capture-gap-dark",
        ]
        .into_iter()
        .zip(gap_names)
        {
            let gap = text_for(language, key);
            assert_eq!(gap, expected);
            let hud = format_for(language, "capture-boolean-hud", &[("gap", gap.into())]);
            assert!(
                hud.contains(gap) && !hud.contains("$gap") && !hud.contains("capture-boolean-hud")
            );
        }
    }
}

#[test]
fn alt_sys_messages_keep_capture_and_ctrl_c_commits_copy_intent_and_paints() {
    with_private_input_desktop(|| unsafe {
        let (_restore, mut keys) = keyboard_guard();
        SetKeyboardState(&keys).unwrap();
        let area = RECT {
            left: 0,
            top: 0,
            right: 320,
            bottom: 240,
        };
        let (selected, _) = window::select_capture_with_targets(
            area,
            vec![],
            vec![],
            None,
            false,
            Purpose::Ordinary,
            |hwnd| {
                let s = state(hwnd);
                key(hwnd, VK_TAB.0);
                SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), at(20, 20));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(120, 100));
                SendMessageW(
                    hwnd,
                    WM_SYSKEYDOWN,
                    Some(WPARAM(VK_MENU.0 as usize)),
                    Some(LPARAM(0)),
                );
                SendMessageW(
                    hwnd,
                    WM_SYSCOMMAND,
                    Some(WPARAM(SC_KEYMENU as usize)),
                    Some(LPARAM(0)),
                );
                SendMessageW(
                    hwnd,
                    WM_SYSKEYUP,
                    Some(WPARAM(VK_MENU.0 as usize)),
                    Some(LPARAM(0)),
                );
                assert_eq!(GetCapture(), hwnd);
                assert!(!s.done.get());
                SendMessageW(hwnd, WM_LBUTTONUP, None, at(120, 100));

                let bmp = crate::software_dib::Bitmap::new(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: 320,
                        height: 240,
                    },
                )
                .unwrap();
                paint::render(s.outline.get(), s, bmp.dc(), &area).unwrap();
                GdiFlush().ok().unwrap();
                assert_eq!(GetPixel(bmp.dc(), 100, 80), paint::KEY);
                assert_eq!(GetPixel(bmp.dc(), 40, 20), COLORREF(0x00F8BD38));
                let hit = s.boolean.borrow().gap_hit.get().unwrap();
                let center = at(
                    ((hit.left + hit.right) / 2) as isize,
                    ((hit.top + hit.bottom) / 2) as isize,
                );
                SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), center);
                SendMessageW(hwnd, WM_LBUTTONUP, None, center);
                assert_eq!(
                    s.boolean.borrow().gap,
                    otter_core::capture_boolean_region::GapFill::White
                );

                keys[VK_CONTROL.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                key(hwnd, 0x43);
                assert!(s.done.get() && s.accepted.get());
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(selected.intent, Intent::CopyOnly);
        assert_eq!(
            selected,
            SelectedCapture::plain(
                RECT {
                    left: 20,
                    top: 20,
                    right: 120,
                    bottom: 100
                },
                Intent::CopyOnly
            )
        );
    });
}
