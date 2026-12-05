//! Optional visual artifacts from real HWND painting, without screen capture or changes in focus.
use windows::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub(super) unsafe fn print(h: HWND, name: &str) {
    print_with_surface(h, name, super::modal_shell::bg_modal());
}

pub(super) unsafe fn print_with_surface(h: HWND, name: &str, surface: u32) {
    let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") else {
        return;
    };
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
    SendMessageW(
        h,
        WM_PRINT,
        Some(WPARAM(dc.0 as usize)),
        Some(LPARAM(4 | 8 | 16)),
    );
    GdiFlush().ok().unwrap();
    let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), (r.right * r.bottom * 4) as usize);
    let rgb: Vec<_> = bytes
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    SelectObject(dc, old);
    assert!(DeleteObject(bmp.into()).as_bool() && DeleteDC(dc).as_bool());
    let [_, red, green, blue] = surface.to_be_bytes();
    assert!(
        rgb.chunks_exact(3).any(|p| p == [red, green, blue]),
        "missing modal surface: {name}"
    );
    let file =
        std::fs::File::create_new(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut png = png::Encoder::new(file, r.right as u32, r.bottom as u32);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(&rgb).unwrap();
}
