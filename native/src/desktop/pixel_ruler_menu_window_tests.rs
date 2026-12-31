//! Real buffered popup HWND painting on a private desktop, not foreground input acceptance.
use super::*;
use std::{cell::RefCell, rc::Rc};
use windows::Win32::Graphics::Gdi::{BitBlt, InvalidateRect, SRCCOPY};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
struct Observe;
impl Drop for Observe {
    fn drop(&mut self) {
        crate::native_menu::panel::PAINT_OBSERVER.with_borrow_mut(|o| *o = None);
    }
}
#[test]
fn ruler_visibility_popup_buffers_real_paint_and_accepts_keyboard_selection() {
    use neuro_mini_ui::theme::{Graphite, Preference};
    for (mode, theme, suffix) in [
        (Preference::Dark, Graphite::Dark, ""),
        (Preference::Light, Graphite::Light, "-light"),
    ] {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(move || unsafe {
            let _apt = crate::desktop::Apartment::new().unwrap();
            crate::desktop::chrome_skin::test_mode(mode);
            let f = Fixture::with_visibility(true);
            let id = edit_properties::RULER_VISIBILITY;
            let count = 3;
            let rows = edit_properties::rulers::visibility_entries(1).unwrap();
            assert_eq!(rows.len(), count);
            assert!(rows.iter().all(|r| r.thumbnail.is_some() && r.radio));
            assert_eq!(rows.iter().filter(|r| r.checked).count(), 1);
            assert!(rows[1].label.ends_with("\t✓"));
            let frames = Rc::new(RefCell::new(Vec::new()));
            let saved = frames.clone();
            let _observer = Observe;
            crate::native_menu::panel::PAINT_OBSERVER.with_borrow_mut(|slot| {
                *slot = Some(Box::new(move |dc, r| {
                    // Copy only the buffer painted by our own menu, never a desktop DC.
                    let dib = crate::software_dib::Bitmap::new(
                        windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                            width: r.right as u32,
                            height: r.bottom as u32,
                        },
                    )
                    .unwrap();
                    BitBlt(dib.dc(), 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY).unwrap();
                    let mut pixels = vec![0; (r.right * r.bottom * 4) as usize];
                    dib.copy_into(&mut pixels).unwrap();
                    saved.borrow_mut().push((r.right, r.bottom, pixels));
                }));
            });
            let mut menu = crate::native_menu::cascade::Cascade::test_open_compact(
                f.owner.0,
                rows,
                POINT { x: 100, y: 100 },
            )
            .unwrap();
            let hwnd = menu.test_root().unwrap();
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r).unwrap();
            let row = r.bottom / count as i32;
            for index in 0..=count {
                if index > 0 {
                    SendMessageW(
                        hwnd,
                        WM_MOUSEMOVE,
                        None,
                        Some(LPARAM(
                            50 | ((((index as i32 - 1) * row + row / 2) as isize) << 16),
                        )),
                    );
                    menu.poll().unwrap();
                }
                InvalidateRect(Some(hwnd), None, true).unwrap();
                SendMessageW(hwnd, WM_PAINT, None, None);
            }
            assert!(frames.borrow().len() >= count + 1);
            // The DIB stores the low three bytes of RGB in little-endian order.
            let colors = theme.colors();
            let edge = colors.edge.to_le_bytes();
            let panel = colors.panel.to_le_bytes();
            let hot = colors.hot.to_le_bytes();
            let mut hovered = [false; 3];
            for (i, (w, h, pixels)) in frames.borrow().iter().enumerate() {
                let mut visible_ink = [0; 3];
                for y in 0..*h {
                    let p = &pixels[((y * w + w - 3) * 4) as usize..][..3];
                    if y == 0 || y == *h - 1 {
                        assert_eq!(p, &edge[..3], "{theme:?} frame {i} row {y} outline");
                        continue;
                    }
                    assert!(
                        p == &panel[..3] || p == &hot[..3],
                        "{theme:?} menu frame {i} row {y} leaked a non-themed background: {p:?}"
                    );
                    let item = (y / row) as usize;
                    hovered[item] |= p == &hot[..3];
                    // Sample inside the mark column, excluding the hover stripe and label.
                    for x in row / 4..row {
                        let ink = &pixels[((y * w + x) * 4) as usize..][..3];
                        if ink.iter().zip(p).all(|(a, b)| a.abs_diff(*b) >= 100) {
                            visible_ink[item] += 1;
                        }
                    }
                }
                assert!(
                    visible_ink.iter().all(|&n| n >= 8),
                    "{theme:?} frame {i}: insufficient ruler icon contrast: {visible_ink:?}"
                );
                if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                    let path =
                        std::path::Path::new(&dir).join(format!("ruler-menu-{id}-{i}{suffix}.png"));
                    let file = std::fs::File::create_new(path).unwrap();
                    let mut png = png::Encoder::new(file, *w as u32, *h as u32);
                    png.set_color(png::ColorType::Rgb);
                    let rgb: Vec<_> = pixels
                        .chunks_exact(4)
                        .flat_map(|p| [p[2], p[1], p[0]])
                        .collect();
                    png.write_header().unwrap().write_image_data(&rgb).unwrap();
                }
            }
            assert_eq!(hovered, [true; 3], "{theme:?} menu hover");
            for _ in 1..count {
                menu.key(VK_UP.0 as u32).unwrap();
            }
            menu.key(VK_RETURN.0 as u32).unwrap();
            assert_eq!(menu.take_command(), Some(1));
            drop(menu);
            assert!(!IsWindow(Some(hwnd)).as_bool());
        });
    }
}
#[test]
fn ruler_single_toolbar_click_updates_only_current_pin_and_queues_settings() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let other = Fixture::with_visibility(true);
        let f = Fixture::with_visibility(true);
        assert_ne!(f.owner.0, other.owner.0);
        let other_options = other.state.canvas.borrow().ruler.list.options();
        f.state.canvas.borrow_mut().ruler.enabled = true;
        refresh(&f.state);
        for expected in [true, false] {
            assert!(!f.state.ruler_update_requested.get());
            SendMessageW(
                property(&f, edit_properties::RULER_SINGLE),
                BM_CLICK,
                None,
                None,
            );
            dispatch_property(&f);
            assert_eq!(f.state.canvas.borrow().ruler.list.single, expected);
            assert_eq!(f.state.ruler_options.get().single, expected);
            assert!(f.state.ruler_update_requested.replace(false));
            assert!(!f.state.naming_update_requested.get());
            assert_eq!(
                other.state.canvas.borrow().ruler.list.options(),
                other_options
            );
            assert!(!other.state.ruler_update_requested.get());
        }
    });
}
