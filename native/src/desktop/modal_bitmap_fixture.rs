//! Optional visual artifacts from real HWND painting, without screen capture or changes in focus.
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, IntersectClipRect,
    RestoreDC, SaveDC, ScreenToClient, SelectObject, SetViewportOrgEx, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindow, GetWindowLongW, GetWindowRect, SendMessageW, GWL_STYLE, GW_CHILD,
    GW_HWNDLAST, GW_HWNDPREV, PRF_CHILDREN, PRF_CLIENT, PRF_ERASEBKGND, PRF_NONCLIENT, WM_PRINT,
    WS_VISIBLE,
};

pub(super) unsafe fn print(h: HWND, name: &str) {
    print_with_surface(
        h,
        name,
        super::modal_shell::theme(h)
            .map_or_else(super::modal_shell::bg_modal, |t| t.colors().background),
    );
}

/// Run translated visual samples in an isolated test process; restore the previous catalog.
pub(super) fn access_language() -> impl Drop {
    use crate::ui_text::{current_language, set_language, DisplayLanguage};
    struct Restore(DisplayLanguage);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_language(self.0);
        }
    }
    let guard = Restore(current_language());
    if std::env::var_os("OTTER_TEST_ACCESS_ZH").is_some() {
        set_language(DisplayLanguage::SimplifiedChinese);
    }
    guard
}

pub(super) unsafe fn dialog_pair(h: HWND, name: &str) {
    recording_pair(h, name, false);
    assert!(super::strip_theme::modeless::tracks(h));
}

/// Switch the committed appearance on the same HWND, not a second fixture with fresh state.
pub(super) unsafe fn recording_pair(h: HWND, name: &str, strip: bool) {
    use neuro_mini_ui::theme::{Graphite, Preference};
    let mut bounds = RECT::default();
    GetClientRect(h, &mut bounds).unwrap();
    for (mode, t, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        super::strip_theme::publish(mode);
        assert_eq!(super::modal_shell::theme(h), Some(t));
        let (r, rgb) = client_rgb(h);
        assert_eq!(r, bounds);
        let c = t.colors();
        let surface = if strip { c.panel } else { c.background };
        let count = rgb
            .chunks_exact(3)
            .filter(|p| *p == &surface.to_be_bytes()[1..])
            .count();
        assert!(
            count > rgb.len() / 300,
            "{name}-{suffix}: wrong face {surface:06X} ({count} pixels)"
        );
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            save(&dir, &format!("{name}-{suffix}"), surface, r, &rgb);
        }
    }
}

pub(super) unsafe fn print_with_surface(h: HWND, name: &str, surface: u32) {
    let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") else {
        return;
    };
    let (r, rgb) = client_rgb(h);
    save(&dir, name, surface, r, &rgb);
}

pub(super) unsafe fn client_rgb(h: HWND) -> (RECT, Vec<u8>) {
    let mut r = RECT::default();
    GetClientRect(h, &mut r).unwrap();
    assert!((1..=4096).contains(&r.right) && (1..=4096).contains(&r.bottom));
    let dc = CreateCompatibleDC(None);
    assert!(!dc.is_invalid());
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: r.right,
            biHeight: -r.bottom,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
    let old = SelectObject(dc, bmp.into());
    let mut outer = RECT::default();
    GetWindowRect(h, &mut outer).unwrap();
    let flags = PRF_CLIENT | PRF_ERASEBKGND;
    if (outer.right - outer.left, outer.bottom - outer.top) != (r.right, r.bottom)
        && GetWindow(h, GW_CHILD).is_ok()
    {
        // Native WM_PRINT places children relative to the outer window, even
        // when PRF_NONCLIENT is absent. Map them into the client bitmap instead.
        SendMessageW(
            h,
            WM_PRINT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(flags as isize)),
        );
        let mut child = GetWindow(h, GW_CHILD).and_then(|first| GetWindow(first, GW_HWNDLAST));
        while let Ok(control) = child {
            child = GetWindow(control, GW_HWNDPREV);
            if GetWindowLongW(control, GWL_STYLE) as u32 & WS_VISIBLE.0 == 0 {
                continue;
            }
            let mut bounds = RECT::default();
            GetWindowRect(control, &mut bounds).unwrap();
            let mut at = POINT {
                x: bounds.left,
                y: bounds.top,
            };
            ScreenToClient(h, &mut at).ok().unwrap();
            let saved = SaveDC(dc);
            assert_ne!(saved, 0);
            SetViewportOrgEx(dc, at.x, at.y, None).ok().unwrap();
            IntersectClipRect(
                dc,
                0,
                0,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
            );
            // Include the native field frame and scrollbars, not just the text inset.
            SendMessageW(
                control,
                WM_PRINT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM((flags | PRF_NONCLIENT | PRF_CHILDREN) as isize)),
            );
            RestoreDC(dc, saved).ok().unwrap();
        }
    } else {
        SendMessageW(
            h,
            WM_PRINT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM((flags | PRF_CHILDREN) as isize)),
        );
    }
    GdiFlush().ok().unwrap();
    let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), (r.right * r.bottom * 4) as usize);
    let rgb: Vec<_> = bytes
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    SelectObject(dc, old);
    assert!(DeleteObject(bmp.into()).as_bool() && DeleteDC(dc).as_bool());
    (r, rgb)
}

pub(super) fn save(dir: &std::ffi::OsStr, name: &str, surface: u32, r: RECT, rgb: &[u8]) {
    let [_, red, green, blue] = surface.to_be_bytes();
    assert!(
        rgb.chunks_exact(3).any(|p| p == [red, green, blue]),
        "missing modal surface: {name}"
    );
    let file =
        std::fs::File::create_new(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut png = png::Encoder::new(file, r.right as u32, r.bottom as u32);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(rgb).unwrap();
}
