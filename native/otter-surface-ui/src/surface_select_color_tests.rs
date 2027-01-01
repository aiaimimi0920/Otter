//! Draw only owned COMBOBOX lists into memory DIBs, without reading desktop or other-application pixels.
use super::*;
use neuro_mini_ui::theme::{Face, Graphite, Interaction, Preference};
use otter_desktop_kit::strip_theme;
fn bgr(rgb: u32) -> [u8; 3] {
    let [b, g, r, _] = rgb.to_le_bytes();
    [b, g, r]
}
#[path = "surface_select_declared_color_tests.rs"]
mod declared;
#[path = "surface_select_hover_tests.rs"]
mod hover;
use windows::Win32::UI::Controls::{GetComboBoxInfo, COMBOBOXINFO};
unsafe fn pixels(hwnd: HWND, name: &str) -> Vec<[u8; 3]> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect).unwrap();
    assert!((1..=1024).contains(&rect.right) && (1..=1024).contains(&rect.bottom));
    let dc = CreateCompatibleDC(None);
    assert!(!dc.is_invalid());
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: rect.right,
            biHeight: -rect.bottom,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
    let old = SelectObject(dc, bitmap.into());
    let length = rect.right as usize * rect.bottom as usize * 4;
    std::ptr::write_bytes(bits, 0, length);
    SendMessageW(
        hwnd,
        WM_PRINTCLIENT,
        Some(WPARAM(dc.0 as usize)),
        Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)),
    );
    assert!(GdiFlush().as_bool());
    let result: Vec<[u8; 3]> = std::slice::from_raw_parts(bits.cast::<u8>(), length)
        .chunks_exact(4)
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    SelectObject(dc, old);
    let _ = DeleteObject(bitmap.into());
    assert!(DeleteDC(dc).as_bool());
    // Export only this test's memory-rendered output when explicitly enabled for visual review; write no files by default.
    if let Some(directory) = std::env::var_os("OTTER_NATIVE_TEST_ARTIFACTS") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let file = std::fs::File::create(directory.join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, rect.right as u32, rect.bottom as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let rgb: Vec<_> = result.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgb)
            .unwrap();
    }
    result
}
#[test]
fn surface_select_popup_unselected_rows_use_neuro_control_background() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (window, _, hwnd) = mounted();
    window.show().unwrap();
    unsafe {
        SendMessageW(hwnd, CB_SHOWDROPDOWN, Some(WPARAM(1)), None);
        let mut info = COMBOBOXINFO {
            cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
            ..Default::default()
        };
        GetComboBoxInfo(hwnd, &mut info).unwrap();
        let list = info.hwndList;
        let focus = GetFocus();
        for (mode, theme, name) in [
            (Preference::Light, Graphite::Light, "select-popup-light.png"),
            (Preference::Dark, Graphite::Dark, "select-popup.png"),
        ] {
            strip_theme::publish(mode);
            GetComboBoxInfo(hwnd, &mut info).unwrap();
            assert_eq!(info.hwndList, list);
            assert_ne!(SendMessageW(hwnd, CB_GETDROPPEDSTATE, None, None).0, 0);
            assert_eq!(GetFocus(), focus);
            assert_eq!(index(hwnd), 0);
            let pixels = pixels(list, name);
            let c = theme.colors();
            let selected = theme.style(Face::Primary, Interaction::Idle, false);
            for (fill, ink) in [(c.control, c.text), (selected.fill, selected.ink)] {
                let count = pixels.iter().filter(|p| **p == bgr(fill)).count();
                assert!(
                    count > pixels.len() / 4,
                    "{name}: missing row fill {fill:06x} ({count})"
                );
                assert!(pixels.contains(&bgr(ink)), "{name}: missing ink {ink:06x}");
            }
            crate::surface_control_colors::save_sample(list, "select-popup", &pixels);
        }
        SendMessageW(hwnd, CB_SHOWDROPDOWN, Some(WPARAM(0)), None);
    }
    assert!(!window.has_pending_edit());
    assert!(window.take_error().is_none());
}

#[test]
fn surface_select_closed_control_uses_readable_neuro_background() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (window, _, hwnd) = mounted();
    window.show().unwrap();
    unsafe {
        for (mode, theme, name) in [
            (
                Preference::Light,
                Graphite::Light,
                "select-closed-light.png",
            ),
            (Preference::Dark, Graphite::Dark, "select-closed.png"),
        ] {
            strip_theme::publish(mode);
            let pixels = pixels(hwnd, name);
            let c = theme.colors();
            let count = pixels.iter().filter(|p| **p == bgr(c.control)).count();
            assert!(
                count > pixels.len() / 2,
                "{name}: closed field not themed: {count}"
            );
            assert!(pixels.contains(&bgr(c.text)), "{name}: missing field ink");
            crate::surface_control_colors::save_sample(hwnd, "select-closed", &pixels);
        }
    }
    assert!(!window.has_pending_edit());
    assert!(window.take_error().is_none());
}

#[test]
fn surface_select_closed_focus_and_disabled_states_keep_native_policy() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (window, _, hwnd) = mounted();
    window.show().unwrap();
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        assert_eq!(
            windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
            hwnd
        );
        let focused = pixels(hwnd, "select-focused.png");
        let c = Graphite::Dark.colors();
        assert!(focused.contains(&bgr(c.accent)), "missing focus border");
        window.set_input_policy(false, false).unwrap();
        assert!(!windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool());
        let disabled = pixels(hwnd, "select-disabled.png");
        assert!(!disabled.contains(&bgr(c.accent)));
        assert!(
            disabled.contains(&bgr(c.disabled)),
            "disabled text/arrow must remain readable"
        );
        assert_eq!(index(hwnd), 0);
    }
    assert!(!window.has_pending_edit());
    assert!(window.take_error().is_none());
}

#[test]
fn surface_select_closed_print_restores_callers_dc_state() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (window, _, hwnd) = mounted();
    unsafe {
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        SetTextColor(dc, COLORREF(0x010203));
        SetDCBrushColor(dc, COLORREF(0x040506));
        let before = GetCurrentObject(dc, OBJ_FONT);
        SendMessageW(
            hwnd,
            WM_PRINTCLIENT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(PRF_CLIENT as isize)),
        );
        let after = (
            GetTextColor(dc),
            GetDCBrushColor(dc),
            GetCurrentObject(dc, OBJ_FONT),
        );
        assert!(DeleteDC(dc).as_bool());
        assert_eq!(after, (COLORREF(0x010203), COLORREF(0x040506), before));
    }
    assert!(window.take_error().is_none());
}
