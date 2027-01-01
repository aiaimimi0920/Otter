//! Native synthetic mounts only. WM_PRINT targets our own memory DC, never the desktop.
use super::*;
use crate::{modal_shell, strip_theme, surface_control_colors};
use neuro_mini_ui::theme::{Graphite, Preference};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

unsafe fn sample(hwnd: HWND, message: u32, name: &str, colors: &[u32]) {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).unwrap();
    let size = D2D_SIZE_U {
        width: (rect.right - rect.left) as u32,
        height: (rect.bottom - rect.top) as u32,
    };
    assert!((1..=2048).contains(&size.width) && (1..=2048).contains(&size.height));
    let dib = crate::software_dib::Bitmap::new(size).unwrap();
    SendMessageW(
        hwnd,
        message,
        Some(WPARAM(dib.dc().0 as usize)),
        Some(LPARAM(
            (PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND) as isize,
        )),
    );
    let mut bytes = vec![0; (size.width * size.height * 4) as usize];
    dib.copy_into(&mut bytes).unwrap();
    let pixels: Vec<[u8; 4]> = bytes
        .chunks_exact(4)
        .map(|p| [p[0], p[1], p[2], 255])
        .collect();
    for rgb in colors {
        let [b, g, r, _] = rgb.to_le_bytes();
        assert!(
            pixels.contains(&[b, g, r, 255]),
            "{name}: expected {rgb:06x}"
        );
    }
    strip_theme::samples::save_pixels(name, size, &pixels);
}

unsafe fn field_colors(window: &SurfaceWindow, edit: HWND) -> (COLORREF, COLORREF) {
    let dc = CreateCompatibleDC(None);
    assert!(!dc.is_invalid());
    let brush = SendMessageW(
        window.hwnd,
        WM_CTLCOLOREDIT,
        Some(WPARAM(dc.0 as usize)),
        Some(LPARAM(edit.0 as isize)),
    );
    let result = (GetBkColor(dc), GetTextColor(dc));
    assert!(DeleteDC(dc).as_bool());
    assert_ne!(brush.0, 0);
    result
}

#[test]
fn surface_field_theme_keeps_draft_selection_and_only_supplies_missing_channels() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let window = mount();
    let root = window.hwnd;
    assert!(strip_theme::modeless::tracks(root));
    // mount() creates a 240x160 outer window in pixels. At 144 DPI the
    // 180-DIP field's spinner starts at x=240 and would be clipped and disabled.
    let scale = window.viewport().unwrap().ratio();
    if scale > 1. {
        unsafe {
            SetWindowPos(
                root,
                None,
                0,
                0,
                (240. * scale).ceil() as i32,
                (160. * scale).ceil() as i32,
                SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
    }
    let styles = [
        ("input", serde_json::json!({}), None, None),
        ("textarea", serde_json::json!({}), None, None),
        (
            "textarea",
            serde_json::json!({"color":"#123456","background":"#abcdef"}),
            Some(0xabcdef),
            Some(0x123456),
        ),
        (
            "input",
            serde_json::json!({"color":"#000000","background":"#111720"}),
            Some(0x111720),
            Some(0),
        ),
        (
            "textarea",
            serde_json::json!({"color":"#000000","background":"#111720"}),
            Some(0x111720),
            Some(0),
        ),
        (
            "textarea",
            serde_json::json!({"color":"#f7f8ef","background":"#111720"}),
            Some(0x111720),
            Some(0xf7f8ef),
        ),
        ("number", serde_json::json!({}), None, None),
    ];
    for (kind, style, fill, ink) in styles {
        let scene = serde_json::json!({"id":"field", "type":kind, "style":style, "props":{"value":"1.5"},
            "layout":{"width":180,"height":if kind == "textarea" { 62 } else { 32 }}});
        window
            .replace(Scene::parse(scene.to_string().as_bytes()).unwrap())
            .unwrap();
        let edit = child(&window);
        unsafe {
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(2)));
            let mut initial = RECT::default();
            GetWindowRect(edit, &mut initial).unwrap();
            for (mode, theme, suffix) in [
                (Preference::Light, Graphite::Light, "light"),
                (Preference::Dark, Graphite::Dark, "dark"),
            ] {
                strip_theme::publish(mode);
                let c = theme.colors();
                assert_eq!(child(&window), edit);
                let mut bounds = RECT::default();
                GetWindowRect(edit, &mut bounds).unwrap();
                assert_eq!(bounds, initial);
                assert_eq!(text(edit), "1.5");
                assert_eq!(SendMessageW(edit, EM_GETSEL, None, None).0, 1 | (2 << 16));
                assert_eq!(modal_shell::theme(edit), Some(theme));
                if surface_control_colors::enabled() {
                    let bg = fill.unwrap_or(c.field);
                    let fg = ink.unwrap_or(c.text);
                    assert_eq!(
                        field_colors(&window, edit),
                        (modal_shell::bgr(bg), modal_shell::bgr(fg)),
                        "{kind} {suffix}"
                    );
                    if fill.is_none() {
                        sample(edit, WM_PRINT, &format!("surface-{kind}-{suffix}"), &[bg]);
                    }
                    if kind == "number" {
                        let spin = FindWindowExW(Some(root), None, UPDOWN_CLASSW, None).unwrap();
                        let mut step = RECT::default();
                        GetWindowRect(spin, &mut step).unwrap();
                        assert_eq!(
                            [step.left, step.top, step.bottom],
                            [bounds.right, bounds.top, bounds.bottom]
                        );
                        assert!(
                            IsWindowEnabled(spin).as_bool(),
                            "stepper {suffix} at {scale}x"
                        );
                        sample(
                            spin,
                            WM_PRINTCLIENT,
                            &format!("surface-stepper-{suffix}"),
                            &[c.control, c.text, c.edge],
                        );
                        assert_eq!(SendMessageW(spin, UDM_GETPOS32, None, None).0, 0);
                    }
                }
                assert!(!window.has_pending_edit());
            }
        }
    }
    let slider = br##"{"id":"s","type":"slider","style":{"color":"#fbc610","background":"#182330"},"props":{"value":50}}"##;
    window.replace(Scene::parse(slider).unwrap()).unwrap();
    unsafe {
        let hwnd = FindWindowExW(Some(root), None, w!("STATIC"), None).unwrap();
        for (mode, suffix) in [(Preference::Light, "light"), (Preference::Dark, "dark")] {
            strip_theme::publish(mode);
            if surface_control_colors::enabled() {
                sample(
                    hwnd,
                    WM_PRINTCLIENT,
                    &format!("surface-slider-declared-{suffix}"),
                    &[0xfbc610, 0x182330],
                );
            }
            assert!(!window.has_pending_edit());
        }
    }
    assert!(window.take_error().is_none());
    window.close().unwrap();
    assert!(!strip_theme::modeless::tracks(root));
}
