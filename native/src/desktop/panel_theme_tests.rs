//! Render only owned test fixtures, never the screen or a user's document.
use windows::Win32::Foundation::{HWND, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, SendMessageW, WM_PAINT, WM_PRINTCLIENT,
};

// Layered DIBs store premultiplied BGRA; compare the panel away from borders and glyphs.
pub(in crate::desktop) fn check_panel_pixel(name: &str, [b, g, r, a]: [u8; 4]) {
    let [_, red, green, blue] = super::current().colors().panel.to_be_bytes();
    assert!(a > 235, "{name}: panel alpha {a}");
    for (actual, channel) in [r, g, b].into_iter().zip([red, green, blue]) {
        let expected = (u16::from(channel) * u16::from(a) / 255) as u8;
        assert!(
            actual.abs_diff(expected) <= 2,
            "{name}: panel channel {actual} instead of {expected}"
        );
    }
}

pub(in crate::desktop) fn save_pixels(name: &str, size: D2D_SIZE_U, pixels: &[[u8; 4]]) {
    let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") else {
        return;
    };
    let file =
        std::fs::File::create_new(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut png = png::Encoder::new(file, size.width, size.height);
    png.set_color(png::ColorType::Rgb);
    let rgb: Vec<_> = pixels.iter().flat_map(|&[b, g, r, _]| [r, g, b]).collect();
    png.write_header().unwrap().write_image_data(&rgb).unwrap();
}

/// Capture only the buffered paint of an isolated test menu, never desktop pixels.
pub(in crate::desktop) unsafe fn menu(
    owner: HWND,
    name: &str,
    rows: Vec<crate::native_menu::Item>,
) {
    use crate::native_menu::{cascade::Cascade, panel::PAINT_OBSERVER};
    use neuro_mini_ui::theme::Preference;
    use windows::Win32::Graphics::Gdi::{BitBlt, InvalidateRect, SRCCOPY};
    let popup = Cascade::open(owner, rows, POINT { x: 80, y: 80 }).unwrap();
    let window = popup.test_root().unwrap();
    for (mode, suffix) in [(Preference::Light, "light"), (Preference::Dark, "dark")] {
        super::publish(mode);
        let filename = format!("{name}-{suffix}");
        let captured = std::rc::Rc::new(std::cell::RefCell::new(None));
        let done = captured.clone();
        PAINT_OBSERVER.with_borrow_mut(|slot| {
            *slot = Some(Box::new(move |dc, r| {
                let size = D2D_SIZE_U {
                    width: r.right as u32,
                    height: r.bottom as u32,
                };
                if let Ok(dib) = crate::software_dib::Bitmap::new(size) {
                    if BitBlt(dib.dc(), 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY).is_ok() {
                        *done.borrow_mut() = Some((size, dib));
                    }
                }
            }));
        });
        InvalidateRect(Some(window), None, false).ok().unwrap();
        SendMessageW(window, WM_PAINT, None, None);
        PAINT_OBSERVER.with_borrow_mut(|slot| *slot = None);
        let (size, dib) = captured.borrow_mut().take().expect("menu paint");
        let mut bytes = vec![0; (size.width * size.height * 4) as usize];
        dib.copy_into(&mut bytes).unwrap();
        let pixels: Vec<[u8; 4]> = bytes
            .chunks_exact(4)
            .map(|p| p.try_into().unwrap())
            .collect();
        save_pixels(&filename, size, &pixels);
    }
}

pub(in crate::desktop) unsafe fn check(hwnd: HWND, name: &str, verify: impl Fn()) {
    let dir = std::env::var_os("OTTER_TEST_PANEL_DIR");
    let mut initial = RECT::default();
    GetClientRect(hwnd, &mut initial).unwrap();
    let size = D2D_SIZE_U {
        width: initial.right as u32,
        height: initial.bottom as u32,
    };
    let focus = GetFocus();
    let modes = ["Dark", "Light"];
    for mode in modes {
        super::publish(if mode == "Light" {
            neuro_mini_ui::theme::Preference::Light
        } else {
            neuro_mini_ui::theme::Preference::Dark
        });
        let mut bounds = RECT::default();
        GetClientRect(hwnd, &mut bounds).unwrap();
        assert_eq!(bounds, initial);
        assert_eq!(GetFocus(), focus);
        verify();
        let dib = crate::software_dib::Bitmap::new(size).unwrap();
        let print = |out: windows::Win32::Graphics::Gdi::HDC| {
            SendMessageW(hwnd, WM_PRINTCLIENT, Some(WPARAM(out.0 as usize)), None);
            Ok(())
        };
        // The parameter owner already composites children in its own WM_PRINTCLIENT.
        if name == "parameters" {
            print(dib.dc()).unwrap();
        } else {
            neuro_mini_ui::paint_batch::window(hwnd, dib.dc(), print).unwrap();
        }
        let mut bytes = vec![0; (size.width * size.height * 4) as usize];
        dib.copy_into(&mut bytes).unwrap();
        if let Some(dir) = &dir {
            let path = std::path::Path::new(dir).join(format!("{name}-{mode}.png"));
            let mut encoder = png::Encoder::new(
                std::fs::File::create_new(path).unwrap(),
                size.width,
                size.height,
            );
            encoder.set_color(png::ColorType::Rgb);
            let rgb: Vec<_> = bytes
                .chunks_exact(4)
                .flat_map(|p| [p[2], p[1], p[0]])
                .collect();
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgb)
                .unwrap();
        }
        {
            let theme = if mode == "Light" {
                neuro_mini_ui::theme::Graphite::Light
            } else {
                neuro_mini_ui::theme::Graphite::Dark
            };
            let c = theme.colors();
            let count = |rgb: u32| {
                bytes
                    .chunks_exact(4)
                    .filter(|p| p[..3] == rgb.to_le_bytes()[..3])
                    .count()
            };
            assert!(
                count(c.panel) + count(c.low) > bytes.len() / 80,
                "{name} {mode}: missing theme surface"
            );
            assert!(
                bytes
                    .chunks_exact(4)
                    .filter(|p| if mode == "Light" {
                        p[..3].iter().all(|&b| b < 128)
                    } else {
                        p[..3].iter().all(|&b| b > 150)
                    })
                    .count()
                    > 30,
                "{name} {mode}: no content"
            );
        }
    }
    super::publish(neuro_mini_ui::theme::Preference::Dark);
}
