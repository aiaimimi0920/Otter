//! Check the actual pin toolbar and its printed BUTTONs, including a hidden parent during prepare.
use super::*;
use crate::desktop::{chrome_skin, strip_theme};
use neuro_mini_ui::theme::Preference;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Gdi::GetPixel;

unsafe fn bounds(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).unwrap();
    rect
}

unsafe fn verify(panel: HWND, count: i32, dpi: i32, wrapped: bool) {
    let px = |dip: i32| (dip * dpi + 48) / 96;
    // Fourteen fixed buttons, four gaps between five groups and two outer margins.
    let fixed = 14 * 28 + 4 * 8 + 2 * 6;
    let max_width = if wrapped { px(fixed) } else { i32::MAX };
    neuro_mini_ui::resize(panel, max_width, dpi as u32).unwrap();
    let root = bounds(panel);
    let width = root.right - root.left;
    let height = root.bottom - root.top;
    assert_eq!(width, px(fixed + count * 28).min(max_width));
    assert_eq!(height, px(if wrapped { 66 } else { 38 }));
    let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: width as u32,
        height: height as u32,
    })
    .unwrap();
    neuro_mini_ui::paint_batch::window(panel, dib.dc(), |dc| {
        SendMessageW(panel, WM_PRINTCLIENT, Some(WPARAM(dc.0 as usize)), None);
        Ok(())
    })
    .unwrap();
    let pixel = |x, y| {
        GetPixel(dib.dc(), x - root.left, y - root.top)
            .0
            .swap_bytes()
            >> 8
    };
    let crop = bounds(GetDlgItem(Some(panel), i32::from(catalog::CROP)).unwrap());
    let mid = (crop.top + crop.bottom) / 2;
    if count == 0 || wrapped {
        assert_eq!(root.right - crop.right, px(6));
        for x in crop.right..root.right - px(2) {
            assert_eq!(pixel(x, mid), chrome_skin::panel(), "trailing ink at {x}");
        }
    }
    for i in 0..8 {
        let slot = GetDlgItem(Some(panel), i32::from(ext::FIRST) + i).unwrap();
        let shown = GetWindowLongW(slot, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0;
        assert_eq!(shown, i < count, "slot {i}");
        if shown {
            let r = bounds(slot);
            let center = (r.top + r.bottom) / 2;
            let divider = i == 0 && !wrapped;
            let expected = if divider {
                match strip_theme::current() {
                    neuro_mini_ui::theme::Graphite::Dark => 0x2d333d,
                    neuro_mini_ui::theme::Graphite::Light => 0xdce1e4,
                }
            } else {
                chrome_skin::panel()
            };
            assert_eq!(pixel(r.left, center), expected, "slot {i}, {dpi} DPI");
            assert_eq!(pixel(r.left, r.top + px(6)), chrome_skin::panel());
        }
    }
}

#[test]
fn edit_strip_divider_tracks_visible_slots_and_preserves_the_popup_snapshot() {
    unsafe {
        let f = Fixture::new();
        let panel = f.panel.0;
        let crop = GetDlgItem(Some(panel), i32::from(catalog::CROP)).unwrap();
        verify(panel, 0, 96, false);
        setup(&f, crate::loom_extension_snapshot::toolbar_fixture());
        verify(panel, 2, 96, false);
        let message = click(&f, ext::FIRST + 1);
        let mut opened = false;
        ext::execute_with(f.owner.0, &f.state, message.wParam.0, |_, _, _| {
            opened = true;
            f.state.extensions.borrow_mut().snapshot = None;
            refresh(&f.state);
            verify(panel, 2, 96, false);
            Ok(None)
        })
        .unwrap();
        assert!(opened);
        verify(panel, 0, 96, false);
        let mut disabled = crate::loom_extension_snapshot::toolbar_fixture();
        disabled["contributions"]["menus"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        disabled["plugins"][0]["effectivePermissions"] = json!([]);
        setup(&f, disabled);
        assert!(
            !IsWindowEnabled(GetDlgItem(Some(panel), i32::from(ext::FIRST)).unwrap()).as_bool()
        );
        for mode in [Preference::Light, Preference::Dark] {
            strip_theme::publish(mode);
            for dpi in [96, 144] {
                verify(panel, 1, dpi, false);
                verify(panel, 1, dpi, true);
            }
        }
        assert_eq!(
            GetDlgItem(Some(panel), i32::from(catalog::CROP)).unwrap(),
            crop
        );
    }
}
