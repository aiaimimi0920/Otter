//! Actual owned hidden manager window: queue commands then close in one message pump; never consume startup intents from destroyed owners.
use super::*;
use crate::desktop::{
    modal_bitmap_fixture as fixture, modal_shell, strip_theme, workspace_window_fixture,
};
use neuro_mini_ui::theme::{Face, Graphite, Interaction, Preference};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODA_DRAWENTIRE, ODS_FLAGS, ODS_SELECTED, ODT_MENU,
};
#[test]
fn queued_output_command_is_not_consumed_after_manager_close() {
    let output = crate::tile_tests::output();
    let window = unsafe { create(&[output]).unwrap() };
    assert_eq!(window.take_action(), Some(0));
    unsafe {
        assert!(!IsWindowVisible(window.hwnd).as_bool());
        PostMessageW(Some(window.hwnd), WM_COMMAND, WPARAM(100), LPARAM(0)).unwrap();
        PostMessageW(Some(window.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
    }
    pump().unwrap();
    assert!(window.state.closed.get());
    assert_eq!(
        window.state.action.get(),
        100,
        "the command really reached this owner"
    );
    assert_eq!(
        window.take_action(),
        None,
        "closed owner cannot launch an output"
    );
    title(&window, "must not write the destroyed HWND");
    unsafe {
        assert!(!IsWindow(Some(window.hwnd)).as_bool());
    }
}

#[test]
fn tile_graphite_manager_and_outputs_keep_native_menu_ids_and_keyboard_intents() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = fixture::access_language();
        let displays = [
            ("Studio", 2560, 1440),
            ("Studio & Desk", 1920, 1080),
            ("Projector", 3840, 2160),
        ]
        .map(|(name, width, height)| crate::tile_outputs::TileOutput {
            name: name.into(),
            width,
            height,
            ..crate::tile_tests::output()
        });
        let window = create(&displays).unwrap();
        let h = window.hwnd;
        let bar = GetMenu(h);
        let submenu = GetSubMenu(bar, 3);
        for (mode, theme, suffix) in [
            (Preference::Light, Graphite::Light, "light"),
            (Preference::Dark, Graphite::Dark, "dark"),
        ] {
            strip_theme::publish(mode);
            assert_eq!(modal_shell::theme(h), Some(theme));
            assert_eq!(GetMenu(h), bar);
            assert_eq!(GetSubMenu(bar, 3), submenu);
            assert_eq!(GetMenuItemCount(Some(bar)), 4);
            assert_eq!(GetMenuItemCount(Some(submenu)), 3);
            for i in 0..3 {
                assert_eq!(GetMenuItemID(bar, i), 1 + i as u32);
                assert_eq!(GetMenuItemID(submenu, i), 100 + i as u32);
            }
            paint_menu(h, bar, theme, suffix, false);
            paint_menu(h, submenu, theme, suffix, true);
            let key = |ch: u8| {
                SendMessageW(
                    h,
                    WM_MENUCHAR,
                    Some(WPARAM(ch as usize)),
                    Some(LPARAM(submenu.0 as isize)),
                )
                .0
            };
            assert_eq!(key(b's'), (MNC_SELECT << 16) as isize);
            assert_eq!(key(b'p'), ((MNC_EXECUTE << 16) | 2) as isize);
            assert_eq!(
                window.take_action(),
                Some(0),
                "painting must not issue an intent"
            );
            for id in [1, 2, 3, 100, 101, 102] {
                SendMessageW(h, WM_COMMAND, Some(WPARAM(id)), None);
                assert_eq!(window.take_action(), Some(id as u32));
            }
        }
        drop(window);
        assert!(!strip_theme::modeless::tracks(h));
        assert!(!IsMenu(bar).as_bool() && !IsMenu(submenu).as_bool());
    });
}

// Request real owner-draw rows at their measured sizes. No screen, system menu
// window, visible output or pairing worker is involved in the visual fixtures.
unsafe fn paint_menu(hwnd: HWND, menu: HMENU, theme: Graphite, suffix: &str, outputs: bool) {
    let mut size = D2D_SIZE_U::default();
    let mut items = Vec::new();
    for i in 0..GetMenuItemCount(Some(menu)) as u32 {
        let mut info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_DATA | MIIM_FTYPE | MIIM_ID,
            ..Default::default()
        };
        GetMenuItemInfoW(menu, i, true, &mut info).unwrap();
        assert!(info.fType.contains(MFT_OWNERDRAW));
        let mut measure = MEASUREITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: info.wID,
            itemData: info.dwItemData,
            ..Default::default()
        };
        assert_eq!(
            SendMessageW(
                hwnd,
                WM_MEASUREITEM,
                None,
                Some(LPARAM(std::ptr::addr_of_mut!(measure) as isize))
            )
            .0,
            1
        );
        assert!(measure.itemWidth > 100 && measure.itemHeight >= 32);
        let left = if outputs { 0 } else { size.width };
        let top = if outputs { size.height } else { 0 };
        size.width = left + measure.itemWidth;
        size.height = top + measure.itemHeight;
        items.push(DRAWITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: info.wID,
            itemData: info.dwItemData,
            hwndItem: HWND(menu.0),
            itemAction: ODA_DRAWENTIRE,
            itemState: if outputs && i == 1 {
                ODS_SELECTED
            } else {
                ODS_FLAGS::default()
            },
            rcItem: RECT {
                left: left as i32,
                top: top as i32,
                right: size.width as i32,
                bottom: size.height as i32,
            },
            ..Default::default()
        });
    }
    let first_bottom = items[0].rcItem.bottom as usize;
    let dib = crate::software_dib::Bitmap::new(size).unwrap();
    for mut item in items {
        item.hDC = dib.dc();
        assert_eq!(
            SendMessageW(
                hwnd,
                WM_DRAWITEM,
                None,
                Some(LPARAM(std::ptr::addr_of!(item) as isize))
            )
            .0,
            1
        );
    }
    let mut bytes = vec![0; (size.width * size.height * 4) as usize];
    dib.copy_into(&mut bytes).unwrap();
    let rgb: Vec<_> = bytes
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    let count = |color: u32| {
        rgb.chunks_exact(3)
            .filter(|p| *p == &color.to_be_bytes()[1..])
            .count()
    };
    let panel = theme.colors().panel;
    assert!(count(panel) > rgb.len() / 10);
    if outputs {
        // Verify both columns contain actual glyph pixels on an idle row.
        let w = size.width as usize;
        let first = &rgb[..w * first_bottom * 3];
        let ink = |p: &[u8]| p != &panel.to_be_bytes()[1..];
        for columns in [w / 9..w / 2, 2 * w / 3..w] {
            assert!(first
                .chunks_exact(w * 3)
                .any(|line| line[columns.start * 3..columns.end * 3]
                    .chunks_exact(3)
                    .any(ink)));
        }
    } else {
        let primary = theme.style(Face::Primary, Interaction::Idle, false);
        assert!(count(primary.fill) > 100);
    }
    if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
        let name = if outputs {
            "tile-outputs"
        } else {
            "tile-manager"
        };
        let r = RECT {
            right: size.width as i32,
            bottom: size.height as i32,
            ..Default::default()
        };
        fixture::save(&dir, &format!("{name}-{suffix}"), panel, r, &rgb);
    }
}
