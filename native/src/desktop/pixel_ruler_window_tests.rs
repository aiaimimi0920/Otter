//! Real menu commands, client/nonclient hover and presentation on a private
//! desktop. The negative HWND coordinate is synthetic, not a display change.
use super::*;
use crate::desktop::{self, context_menu, export, pixel_ruler_hud as hud};
use otter_core::pixel_edge_measure::Surface;
use windows::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};

fn packed(p: POINT) -> LPARAM {
    LPARAM(((p.x as u16 as u32) | ((p.y as u16 as u32) << 16)) as i32 as isize)
}
#[test]
fn menu_and_pin_alt_r_drag_paint_a_segment_without_changing_export() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(false);
        let hwnd = f.owner.0;
        let mut c = desktop::canvas::Canvas::new(Some(desktop::image::Image {
            width: 200,
            height: 160,
            pixels: [31, 77, 95, 255].repeat(200 * 160).into(),
        }))
        .unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.select_tool(crate::editor::Tool::Pan);
        *f.state.canvas.borrow_mut() = c;
        software_host(hwnd);
        SetWindowPos(
            hwnd,
            None,
            -400,
            80,
            320,
            260,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        let paint = || {
            InvalidateRect(Some(hwnd), None, false).unwrap();
            SendMessageW(hwnd, WM_PAINT, None, None);
        };
        let png = || {
            let c = f.state.canvas.borrow();
            export::style::Snapshot::default()
                .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
                .unwrap()
        };
        let baseline = png();
        // Resident message settlement binds the extension projection even when
        // a fresh capture has no attachments. Do not test a pre-settlement pin.
        desktop::extension_overlay::sync(hwnd, &f.state).unwrap();
        assert!(f.state.canvas.borrow().extension_views.is_some());
        for (entry, zoom) in [("menu", 1.), ("toolbar", 1.5), ("canvas", 1.)] {
            let menu = entry == "menu";
            {
                let mut c = f.state.canvas.borrow_mut();
                // Each entry scenario starts with no completed rulers. Persistence
                // across mode switches is covered by the multi-ruler fixture.
                c.ruler.list.marks.clear();
                c.ruler.list.marks_changed();
                c.viewport.origin = Default::default();
                c.viewport.scale = zoom * 96. / GetDpiForWindow(hwnd) as f32;
            }
            paint();
            let pixel = |x, y| {
                f.state
                    .canvas
                    .borrow()
                    .ruler_strip(desktop::ruler_surface::Strip { x, y, w: 1, h: 1 })
                    .unwrap()
                    .pixels
            };
            let sample = || pixel(48, 48);
            let before = sample();
            let end_before = pixel(84, 84);
            if menu {
                context_menu::execute(hwnd, &f.state, hud::TOGGLE).unwrap();
            } else {
                // A focused strip button receives the system key, not the canvas.
                let button = if entry == "canvas" {
                    hwnd
                } else {
                    GetDlgItem(Some(f.panel.0), 0x6101).unwrap()
                };
                let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(button));
                PostMessageW(
                    Some(button),
                    WM_SYSKEYDOWN,
                    WPARAM(b'R' as usize),
                    LPARAM(1 << 29),
                )
                .unwrap();
                let mut m = MSG::default();
                assert!(PeekMessageW(
                    &mut m,
                    Some(button),
                    WM_SYSKEYDOWN,
                    WM_SYSKEYDOWN,
                    PM_REMOVE
                )
                .as_bool());
                assert!(desktop::tool_panel::ruler_key(&f.state, &m));
            }
            assert!(f.state.canvas.borrow().ruler.enabled);
            paint();
            assert_eq!(
                sample(),
                before,
                "entering measurement must not cover the image"
            );
            SendMessageW(
                hwnd,
                WM_MOUSEMOVE,
                None,
                Some(packed(POINT { x: -1, y: -1 })),
            );
            paint();
            paint();
            assert_eq!(
                sample(),
                before,
                "a hover miss must not paint an idle instruction"
            );
            assert!(f.state.canvas.borrow().ruler.reading.is_none());
            let bounds = || {
                let mut r = RECT::default();
                GetWindowRect(hwnd, &mut r).unwrap();
                r
            };
            let original = bounds();
            let mut start = POINT { x: 24, y: 24 };
            assert!(ClientToScreen(hwnd, &mut start).as_bool());
            assert_eq!(
                SendMessageW(hwnd, WM_NCHITTEST, None, Some(packed(start))).0,
                HTCLIENT as isize
            );
            let pt = |n| Some(packed(POINT { x: n, y: n }));
            if menu {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, pt(24));
            } else {
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    Some(WPARAM(HTCAPTION as usize)),
                    Some(packed(start)),
                );
            }
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), pt(66));
            assert_eq!(
                windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
                hwnd
            );
            assert_eq!(
                windows::Win32::UI::Input::KeyboardAndMouse::GetCapture(),
                hwnd,
                "capture while dragging (menu={menu}, zoom={zoom})"
            );
            paint();
            assert_eq!(
                f.state.canvas.borrow().ruler.segment_size(),
                Some([(42. / zoom) as u32; 2])
            );
            SendMessageW(hwnd, WM_LBUTTONUP, None, pt(84));
            paint();
            assert_ne!(sample(), before, "submitted line on own software surface");
            assert_ne!(pixel(84, 84), end_before, "released endpoint not painted");
            assert_eq!(pixel(84, 75), end_before, "outside segment and label");
            assert_eq!(bounds(), original);
            assert_eq!(
                f.state.canvas.borrow().ruler.segment_size(),
                Some([(60. / zoom) as u32; 2])
            );
            assert_eq!(png(), baseline);
            if entry == "canvas" {
                if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                    // Copy only this fixture's synthetic, submitted software surface.
                    let mut r = RECT::default();
                    GetClientRect(hwnd, &mut r).unwrap();
                    assert!((1..=320).contains(&r.right) && (1..=260).contains(&r.bottom));
                    let mut rgb = Vec::new();
                    for y in 0..r.bottom as u32 {
                        let row = f
                            .state
                            .canvas
                            .borrow()
                            .ruler_strip(desktop::ruler_surface::Strip {
                                x: 0,
                                y,
                                w: r.right as u32,
                                h: 1,
                            })
                            .unwrap();
                        rgb.extend(row.pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
                    }
                    let file =
                        std::fs::File::create_new(std::path::Path::new(&dir).join("ruler.png"))
                            .unwrap();
                    let mut encoder = png::Encoder::new(file, r.right as u32, r.bottom as u32);
                    encoder.set_color(png::ColorType::Rgb);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(&rgb)
                        .unwrap();
                }
            }
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, pt(24));
            SendMessageW(hwnd, WM_CANCELMODE, None, None);
            assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 1);
            assert_ne!(
                windows::Win32::UI::Input::KeyboardAndMouse::GetCapture(),
                hwnd
            );
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, pt(24));
            SendMessageW(
                hwnd,
                WM_DPICHANGED,
                Some(WPARAM((144 << 16) | 144)),
                Some(LPARAM(&original as *const RECT as isize)),
            );
            assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 1);
            assert_ne!(
                windows::Win32::UI::Input::KeyboardAndMouse::GetCapture(),
                hwnd
            );
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(27)), None);
            assert!(!f.state.canvas.borrow().ruler.enabled);
            paint();
            assert_eq!(sample(), before);
        }
    });
}
#[test]
fn private_pin_hover_measures_only_presented_mask_in_export_coordinates() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(false);
        let hwnd = f.owner.0;
        let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
        c.software_renderer = true;
        c.select_tool(crate::editor::Tool::Pan);
        *f.state.canvas.borrow_mut() = c;
        software_host(hwnd);
        SetWindowPos(
            hwnd,
            None,
            -420,
            80,
            180,
            160,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let paint = || {
            InvalidateRect(Some(hwnd), None, false).ok().unwrap();
            SendMessageW(hwnd, WM_PAINT, None, None);
        };
        paint();
        let menu = context_menu::build(&f.state).unwrap();
        assert_eq!(
            GetMenuState(menu.0, hud::TOGGLE as u32, MF_BYCOMMAND),
            u32::MAX
        );
        drop(menu);
        context_menu::execute(hwnd, &f.state, hud::TOGGLE).unwrap();
        let expected = {
            let c = f.state.canvas.borrow();
            let png = export::style::Snapshot::default()
                .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
                .unwrap();
            let im = export::decode_png(png.to_vec());
            let r = Surface::from_flattened_pbgra(&im.pixels, im.width, im.height)
                .unwrap()
                .measure(20, 20, 0)
                .unwrap();
            assert_eq!(r.size(), [21, 21]);
            (
                r.size(),
                [
                    r.left,
                    r.top,
                    im.width - r.right - 1,
                    im.height - r.bottom - 1,
                ],
            )
        };
        for (browse, zoom) in [(true, 1.), (false, 1.5)] {
            let dpi = GetDpiForWindow(hwnd) as f32;
            {
                let mut c = f.state.canvas.borrow_mut();
                c.select_tool(if browse {
                    crate::editor::Tool::Pan
                } else {
                    crate::editor::Tool::Brush
                });
                c.viewport.origin = crate::viewport::Point {
                    x: -4. * 96. / dpi,
                    y: 2. * 96. / dpi,
                };
                c.viewport.scale = zoom * 96. / dpi;
            }
            let mut p = POINT {
                x: (20. * zoom - 4.) as i32,
                y: (20. * zoom + 2.) as i32,
            };
            let msg = if browse {
                assert!(ClientToScreen(hwnd, &mut p).as_bool());
                assert!(
                    p.x < 0,
                    "fixture must exercise signed nonclient coordinates"
                );
                WM_NCMOUSEMOVE
            } else {
                WM_MOUSEMOVE
            };
            SendMessageW(
                hwnd,
                msg,
                Some(WPARAM(if browse { HTCAPTION as usize } else { 0 })),
                Some(packed(p)),
            );
            paint();
            let r = f
                .state
                .canvas
                .borrow()
                .ruler
                .reading
                .expect("confirmed clean presentation");
            assert_eq!((r.size, r.margins), expected, "browse={browse} zoom={zoom}");
            // Painting the HUD does not feed it back to its own measurement.
            paint();
            assert_eq!(f.state.canvas.borrow().ruler.reading, Some(r));
        }
        let menu = context_menu::build(&f.state).unwrap();
        assert_eq!(
            GetMenuState(menu.0, hud::TOLERANCE as u32, MF_BYCOMMAND),
            u32::MAX
        );
        context_menu::execute(hwnd, &f.state, hud::TOLERANCE).unwrap();
        assert_eq!(f.state.canvas.borrow().ruler.tolerance, 8);
        let mut c = f.state.canvas.borrow_mut();
        c.editor
            .begin(
                crate::editor::Tool::Mosaic,
                crate::viewport::Point { x: 10., y: 10. },
            )
            .unwrap();
        drop(c);
        paint();
        assert!(f.state.canvas.borrow().ruler.reading.is_none());
        SendMessageW(
            hwnd,
            WM_SYSKEYDOWN,
            Some(WPARAM(b'R' as usize)),
            Some(LPARAM(1 << 29)),
        );
        assert!(!f.state.canvas.borrow().ruler.enabled);
        SendMessageW(
            hwnd,
            WM_SYSKEYDOWN,
            Some(WPARAM(b'R' as usize)),
            Some(LPARAM((1 << 29) | (1 << 30))),
        );
        assert!(
            !f.state.canvas.borrow().ruler.enabled,
            "key repeat must not toggle"
        );
        assert!(
            f.state.canvas.borrow().editor.draft().is_some(),
            "toggle cannot cancel redaction"
        );
        let c = f.state.canvas.borrow();
        let (ext96, out96) = hud::local_extent(&c, [400, 320], 96).unwrap();
        let (ext144, out144) = hud::local_extent(&c, [600, 480], 144).unwrap();
        let (ext192, out192) = hud::local_extent(&c, [800, 640], 192).unwrap();
        assert_eq!(out96, out144);
        assert_eq!(out96, out192);
        assert!((ext144[0] - ext96[0] * 1.5).abs() < 1e-6);
        assert!((ext192[0] - ext96[0] * 2.0).abs() < 1e-6);
    });
}
#[test]
fn secondary_property_button_forwards_alt_r_while_edit_keeps_input() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(false);
        let hwnd = f.owner.0;
        let mut c = desktop::canvas::Canvas::new(Some(desktop::image::Image {
            width: 120,
            height: 90,
            pixels: [31, 77, 95, 255].repeat(120 * 90).into(),
        }))
        .unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.select_tool(crate::editor::Tool::Text);
        *f.state.canvas.borrow_mut() = c;
        let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        desktop::edit_properties::refresh(&f.state);
        let prop = neuro_mini_ui::property_window(f.panel.0).unwrap();
        let _ = ShowWindow(prop, SW_SHOWNOACTIVATE);
        let button = FindWindowExW(Some(prop), None, windows::core::w!("BUTTON"), None).unwrap();
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(button));
        assert_eq!(
            windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
            button
        );
        let alt_r = |target| {
            PostMessageW(
                Some(target),
                WM_SYSKEYDOWN,
                WPARAM(b'R' as usize),
                LPARAM(1 << 29),
            )
            .unwrap();
            let mut m = MSG::default();
            assert!(PeekMessageW(
                &mut m,
                Some(target),
                WM_SYSKEYDOWN,
                WM_SYSKEYDOWN,
                PM_REMOVE
            )
            .as_bool());
            m
        };
        let on = alt_r(button);
        assert!(desktop::tool_panel::translate(&f.state, &on));
        assert!(f.state.canvas.borrow().ruler.enabled);
        // Enabling rulers replaces the text properties with the ruler toolbar.
        // Send the second shortcut to the actual new child HWND.
        let prop = neuro_mini_ui::property_window(f.panel.0).unwrap();
        let button = FindWindowExW(Some(prop), None, windows::core::w!("BUTTON"), None).unwrap();
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(button));
        let off = alt_r(button);
        assert!(desktop::tool_panel::translate(&f.state, &off));
        assert!(!f.state.canvas.borrow().ruler.enabled);
        let prop = neuro_mini_ui::property_window(f.panel.0).unwrap();
        let edit = FindWindowExW(Some(prop), None, windows::core::w!("EDIT"), None).unwrap();
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(edit));
        assert_eq!(
            windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
            edit
        );
        let ignored = alt_r(edit);
        let _ = desktop::tool_panel::translate(&f.state, &ignored);
        assert!(
            !f.state.canvas.borrow().ruler.enabled,
            "focused EDIT must not toggle the pixel ruler on Alt+R"
        );
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        f.state.pin_locked.set(true);
        let menu = context_menu::build(&f.state).unwrap();
        assert_eq!(
            GetMenuState(menu.0, hud::TOGGLE as u32, MF_BYCOMMAND),
            u32::MAX
        );
        context_menu::execute(hwnd, &f.state, hud::TOGGLE).unwrap();
        assert!(
            !f.state.canvas.borrow().ruler.enabled,
            "stale menu command after locking"
        );
        let locked = alt_r(hwnd);
        assert!(!desktop::tool_panel::ruler_key(&f.state, &locked));
        assert!(desktop::pixel_ruler_hud::shortcut(
            hwnd,
            &f.state,
            locked.wParam,
            locked.lParam,
        ));
        assert!(
            !f.state.canvas.borrow().ruler.enabled,
            "locked pin must not toggle the pixel ruler on Alt+R"
        );
        f.state.pin_locked.set(false);
    });
}
