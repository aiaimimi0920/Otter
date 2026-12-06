//! Real buffered popup HWND painting on a private desktop, not foreground input acceptance.
use super::*;
use std::{cell::RefCell, rc::Rc};
use windows::Win32::{Graphics::Gdi::*, UI::Input::KeyboardAndMouse::*};
struct Observe;
impl Drop for Observe {
    fn drop(&mut self) {
        crate::native_menu::panel::PAINT_OBSERVER.with_borrow_mut(|o| *o = None);
    }
}
#[test]
fn ruler_visibility_popup_buffers_real_paint_and_accepts_keyboard_selection() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        {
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
            for (i, (w, h, pixels)) in frames.borrow().iter().enumerate() {
                for y in 0..*h {
                    let p = &pixels[((y * w + w - 3) * 4) as usize..][..3];
                    assert!(
                        p == [24, 18, 14] || p == [44, 34, 24],
                        "menu frame {i} row {y} leaked a non-themed background: {p:?}"
                    );
                }
                if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                    let path = std::path::Path::new(&dir).join(format!("ruler-menu-{id}-{i}.png"));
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
            for _ in 1..count {
                menu.key(VK_UP.0 as u32).unwrap();
            }
            menu.key(VK_RETURN.0 as u32).unwrap();
            assert_eq!(menu.take_command(), Some(1));
            drop(menu);
            assert!(!IsWindow(Some(hwnd)).as_bool());
        }
    });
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
