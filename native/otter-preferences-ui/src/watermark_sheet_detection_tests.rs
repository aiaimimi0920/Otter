//! Exercise the native result EDIT, not a substitute layout or a synthetic text setter.
use super::super::preferences_watermark_modal::Sheet;
use super::*;
use crate::{
    watermark_detector::Input, workspace_window_fixture::with_private_input_desktop, Apartment,
    Window,
};
use otter_core::invisible_watermark::{embed_bgra, Algorithm, Strength, MAX_PAYLOAD_BYTES};
use std::time::{Duration, Instant};
use windows::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINESCROLL, EM_SETSEL};

const KEY: &str = "test-watermark";

fn carrier(payload: &str) -> crate::pixels::Pixels {
    let mut pixels = [128, 128, 128, 255].repeat(128 * 64);
    embed_bgra(
        &mut pixels,
        128,
        64,
        payload,
        Algorithm::Lsb,
        Strength::Standard,
        KEY,
    )
    .unwrap();
    let mut rgba = vec![0u8; pixels.len()];
    for (src, dst) in pixels.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 128, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba)
        .unwrap();
    out.into()
}

unsafe fn detect(sheet: &mut Sheet, path: PathBuf) {
    let hwnd = sheet.hwnd();
    let key = edit(hwnd, WSlot::DetKey);
    let output = edit(hwnd, WSlot::DetOut);
    // Bypass only the OS file picker; use the real worker, timer, and window procedure.
    (*host(hwnd)).start_detect(hwnd, Input::File(path));
    assert!(!IsWindowEnabled(key).as_bool());
    assert!(text(output).is_empty());
    let start = Instant::now();
    while (*host(hwnd)).det_job.is_some() {
        assert!(start.elapsed() < Duration::from_secs(8));
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            assert_ne!(msg.message, WM_QUIT);
            if !sheet.translate(&msg) {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        } else {
            std::thread::yield_now();
        }
    }
    assert!(IsWindowEnabled(key).as_bool());
}

unsafe fn check_result(hwnd: HWND, payload: &str) {
    let output = edit(hwnd, WSlot::DetOut);
    assert!((*host(hwnd)).det_ok);
    assert_eq!((*host(hwnd)).det_payload, payload);
    assert_eq!(text(output), payload);
    let mut class = [0u16; 32];
    let len = GetClassNameW(output, &mut class) as usize;
    assert!(String::from_utf16_lossy(&class[..len]).eq_ignore_ascii_case("EDIT"));
    // A legal payload can fit the normal sheet width. Force soft wrapping on this
    // actual HWND, with unchanged text, then restore normal bounds by switching tabs.
    let dpi = (*host(hwnd)).dpi;
    SetWindowPos(
        output,
        None,
        0,
        0,
        px(dpi, 100),
        px(dpi, 34),
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
    )
    .unwrap();
    let style = GetWindowLongW(output, GWL_STYLE) as u32;
    let required = WS_VSCROLL.0 | (ES_READONLY | ES_MULTILINE | ES_AUTOVSCROLL) as u32;
    assert_eq!(style & required, required);
    assert_eq!(style & (WS_HSCROLL.0 | ES_AUTOHSCROLL as u32), 0);
    SendMessageW(output, EM_LINESCROLL, Some(WPARAM(0)), Some(LPARAM(3)));
    assert!(SendMessageW(output, EM_GETFIRSTVISIBLELINE, None, None).0 > 0);
    SendMessageW(output, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    SendMessageW(output, WM_CHAR, Some(WPARAM(b'x' as usize)), None);
    assert_eq!(
        text(output),
        payload,
        "typing must not replace the selected payload"
    );
    tab(hwnd, 0);
    assert!(!IsWindowVisible(output).as_bool());
    tab(hwnd, 2);
    assert_eq!(edit(hwnd, WSlot::DetOut), output);
    assert_eq!(text(output), payload);
}

#[test]
fn watermark_shared_detector_wraps_and_scrolls_the_complete_payload_read_only() {
    with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let scratch = Scratch::new();
        let path = scratch.0.join("marked.png");
        let payload = "W".repeat(MAX_PAYLOAD_BYTES - 4) + "tail";
        std::fs::write(&path, &carrier(&payload)[..]).unwrap();
        let owner = Window(
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("synthetic"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let mut sheet = Sheet::open(
            owner.0,
            &Default::default(),
            neuro_mini_ui::theme::Preference::Light,
        )
        .unwrap();
        let hwnd = sheet.hwnd();
        assert!(!IsWindowEnabled(owner.0).as_bool());
        check_chrome(hwnd, Graphite::Light, false);
        check_geometry(hwnd);
        tab(hwnd, 1);
        assert!(layout(hwnd).rect_of(WHit::LensXray).is_none());
        tab(hwnd, 2);
        check_empty_detector(hwnd, Graphite::Light);
        enter(hwnd, WSlot::DetKey, KEY);
        detect(&mut sheet, path);
        check_result(hwnd, &payload);
        detect(&mut sheet, scratch.0.join("missing.png"));
        assert!(!(*host(hwnd)).det_ok && (&*host(hwnd)).det_payload.is_empty());
        assert_eq!(
            (*host(hwnd)).det_status,
            ui_text::text("watermark-detect-input-failed")
        );
        check_empty_detector(hwnd, Graphite::Light);
        click(hwnd, WHit::Cancel);
        assert!(sheet.is_done() && sheet.take_result().is_none());
        drop(sheet);
        assert!(!IsWindow(Some(hwnd)).as_bool());
        assert!(IsWindowEnabled(owner.0).as_bool());
    });
}
